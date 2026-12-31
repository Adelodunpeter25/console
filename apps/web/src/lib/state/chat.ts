import { sleep } from "$lib/core/abort.ts";
import type { ServerClient } from "$lib/core/client.ts";
import { errorText, NetworkError } from "$lib/core/errors.ts";
import { type Readable, Store, derived } from "$lib/core/store.ts";
import type { SavedPrompt } from "$lib/core/types/prompt.ts";
import { type ImageAttachment, resolveDisplay } from "$lib/core/types/agent.ts";
import type { ContextUsage, RunEvent, RunPrompt } from "$lib/core/types/events.ts";
import {
	type BackgroundWork,
	type FileChange,
	needsReadReport,
	type PendingQuestion,
	type SessionBootstrap,
	type SessionHeader,
	type TurnsPage,
} from "$lib/core/types/session.ts";
import { type ChangeSummary, changeSummary } from "$lib/shared/change-summary.ts";
import { Autocomplete } from "./autocomplete.ts";
import type { Catalog } from "./catalog.ts";
import { ChatSettings } from "./chat-settings.ts";
import { coalesce } from "./coalesce.ts";
import {
	attachmentsOf,
	Composer,
	inlineImage,
	type StagedImage,
	type Submission,
} from "./composer.ts";
import { PromptQueue } from "./prompt-queue.ts";
import { RunController } from "./run-controller.ts";
import type { Sessions } from "./sessions.ts";
import { type Subagent, updateSubagents } from "./subagents.ts";
import { Transcript, type TranscriptView } from "./transcript.ts";

const PAGE_TURNS = 20;
const STOP_ATTEMPTS = 5;
/** The server writes a run's final state just after its last event; a read sent earlier would be lost. */
const READ_AFTER_FINISH_MS = 600;
/** A question reaches the run stream first; only one that did not is worth asking for. */
const QUESTION_GRACE_MS = 2000;
/** How long a run may look finished on the server before this client stops following it. */
const ENDED_GRACE_MS = 5000;
const ENDED_MIN_AGE_MS = 10_000;

export type ChatLaunch = { state: "provisioning" | "failed"; box: boolean; error?: string };

/** Every way the server words the end of a run that someone stopped. */
const ABORT_TEXT = /aborted/i;

export type RunState =
	| { status: "idle" }
	/** The server has not confirmed the prompt yet. */
	| { status: "sending"; startedAt: number }
	| { status: "working"; startedAt: number }
	/** The run goes on, but its stream dropped and is being opened again. */
	| { status: "reconnecting"; startedAt: number };

export type ChatChanges = {
	/** Newest first. */
	files: readonly FileChange[];
	summary?: ChangeSummary;
};

/** A chip over the composer: its words, and the text sent when it is picked. */
export type Chip = { label: string; prompt: string };

export type ChatOptions = {
	sessionId: string;
	/** The saved prompts of the server. */
	prompts: Readable<readonly SavedPrompt[]>;
	client: ServerClient;
	sessions: Sessions;
	catalog: Catalog;
	onClose(): void;
};

/** One prompt this client sent, or one run it joined. */
type ActiveRun = {
	startedAt: number;
	controller?: RunController;
	/** The message and its bubble, until the server confirms it. */
	unsent?: { submission: Submission; key: string };
};

const IDLE: RunState = { status: "idle" };

/** Everything one open chat shows and does. Call `close` when it leaves the screen. */
export class ChatController {
	readonly sessionId: string;
	readonly composer: Composer;
	readonly settings: ChatSettings;
	/** Saved prompts, then the server's proposed next steps, each prompt once. */
	readonly chips: Readable<readonly Chip[]>;
	readonly #client: ServerClient;
	readonly #sessions: Sessions;
	readonly #onClose: () => void;
	readonly #transcript: Transcript;
	readonly #queue: PromptQueue;
	readonly #autocomplete: Autocomplete;
	readonly #run = new Store<RunState>(IDLE);
	readonly #question = new Store<PendingQuestion | undefined>(undefined);
	readonly #context = new Store<ContextUsage | undefined>(undefined);
	readonly #suggestions = new Store<readonly string[]>([]);
	readonly #backgroundWork = new Store<readonly BackgroundWork[]>([]);
	readonly #subagents = new Store<readonly Subagent[]>([]);
	readonly #changes = new Store<ChatChanges>({ files: [] });
	readonly #error = new Store<string | undefined>(undefined);
	readonly #launch = new Store<ChatLaunch | undefined>(undefined);
	/** Ends every wait and request of this chat when it closes. */
	readonly #closed = new AbortController();
	#active?: ActiveRun;
	/** The saved copy of a finished run is being fetched, so its last messages need no reload. */
	#settling = false;
	#loaded = false;
	#changesPartial = false;
	/** Questions answered from here, which a page read just before may still hold. */
	readonly #answered = new Set<string>();
	/** A prompt that was not confirmed. Sent again unchanged, it keeps its id and cannot run twice. */
	#unsent?: { prompt: RunPrompt; images: readonly StagedImage[] };

	constructor({ sessionId, prompts, client, sessions, catalog, onClose }: ChatOptions) {
		this.sessionId = sessionId;
		this.#client = client;
		this.#sessions = sessions;
		this.#onClose = onClose;
		const fail = this.#fail;
		this.#transcript = new Transcript(client.sessions, sessionId);
		this.#queue = new PromptQueue(client.runs, sessionId, fail);
		this.composer = new Composer({ sessionId, runs: client.runs, drafts: client.drafts, fail });
		this.settings = new ChatSettings(client.sessions, sessionId, catalog, fail);
		this.#autocomplete = new Autocomplete({
			assist: client.assist,
			sessionId,
			sessions: () => sessions.items,
			providers: () => catalog.providers.get(),
		});
		this.chips = derived([prompts, this.#suggestions, sessions, this.#run, this.#queue.cards], () => {
			// Chips give way to a run, and to prompts already queued.
			if (this.#run.get().status !== "idle" || this.#queue.cards.get().length) return [];
			const project = sessions.find(sessionId)?.projectId ?? "";
			const saved = prompts
				.get()
				.filter((prompt) => prompt.enabled && (!prompt.projectId || prompt.projectId === project))
				.map((prompt) => ({ label: prompt.name, prompt: prompt.content }));
			const seen = new Set<string>();
			return [...saved, ...this.#suggestions.get().map((text) => ({ label: text, prompt: text }))].filter(({ prompt }) => !seen.has(prompt) && !!seen.add(prompt));
		});
		this.#load();
	}

	get transcript(): Readable<TranscriptView> {
		return this.#transcript.view;
	}

	get run(): Readable<RunState> {
		return this.#run;
	}

	/** The run waits until this is answered. */
	get pendingQuestion(): Readable<PendingQuestion | undefined> {
		return this.#question;
	}

	get queue() {
		return this.#queue.cards;
	}

	get context(): Readable<ContextUsage | undefined> {
		return this.#context;
	}

	/** Prompts the server proposes as the next step. */
	get suggestions(): Readable<readonly string[]> {
		return this.#suggestions;
	}

	get backgroundWork(): Readable<readonly BackgroundWork[]> {
		return this.#backgroundWork;
	}

	get subagents(): Readable<readonly Subagent[]> {
		return this.#subagents;
	}

	/** Files the chat changed. Each turn also carries its own. */
	get changes(): Readable<ChatChanges> {
		return this.#changes;
	}

	/** Where the chat's own folder stands while it is made: provisioning, or failed with the reason. */
	get launch(): Readable<ChatLaunch | undefined> {
		return this.#launch;
	}

	/** Makes the failed worktree or box again. */
	async retryLaunch() {
		const launch = this.#launch.get();
		if (!launch) return;
		this.#launch.set({ ...launch, state: "provisioning", error: undefined });
		try {
			await this.#client.sessions.retryLaunch(this.sessionId, launch.box);
		} catch (error) {
			this.#launch.set({ ...launch, state: "failed", error: errorText(error) });
		}
	}

	/** Gives up on a failed launch: the chat goes to the trash. */
	async discardLaunch() {
		if (await this.#sessions.delete(this.sessionId)) this.#onClose();
	}

	/** The last problem to tell the user about. */
	get error(): Readable<string | undefined> {
		return this.#error;
	}

	/** Earlier prompts, oldest first, to recall in the composer. */
	get promptHistory(): string[] {
		return this.#transcript.prompts;
	}

	dismissError = () => this.#error.set(undefined);

	/** Loads the page before the oldest turn; does nothing while one is loading. */
	async loadOlder() {
		if ((await this.#transcript.loadOlder()) && this.#changesPartial) await this.refreshChanges();
	}

	/** Every prompt of the chat, oldest first, including ones not loaded into the transcript. */
	prompts = () => this.#client.sessions.prompts(this.sessionId);

	/** Stops one running background shell. */
	async cancelBackgroundWork(workId: string) {
		try {
			await this.#client.runs.cancelBackgroundWork(this.sessionId, workId);
			const work = await this.#client.runs.backgroundWork(this.sessionId, this.#closed.signal);
			this.#backgroundWork.set(work);
		} catch (error) {
			this.#fail(`Unable to stop the shell: ${errorText(error)}`);
		}
	}

	/** Fetches what a page left out of one tool call. */
	async loadToolCall(callId: string) {
		await this.#transcript.loadCall(callId).catch(this.#report("Unable to load the tool call"));
	}

	/** Suggestions for the word at the caret; nothing when it is not a trigger. */
	autocomplete = (text: string, cursor: number, signal?: AbortSignal) =>
		this.#autocomplete.suggest(text, cursor, signal);

	/**
	 * Sends the composer's message. While a run is going it waits in the queue, or
	 * with `steer` it stops the current turn and runs next.
	 */
	send({ steer = false }: { steer?: boolean } = {}) {
		const submission = this.composer.take();
		if (!submission) return;
		this.dismissError();
		if (!this.#isRunning) this.#start(submission);
		else if (steer) this.#steerWith(submission);
		else this.#enqueue(submission);
	}

	/** Sends a text that is not in the composer, such as a suggestion. */
	sendText(text: string) {
		const prompt = text.trim();
		if (!prompt) return;
		this.dismissError();
		this.#suggestions.set([]);
		const submission = { prompt, contextFiles: [], images: [], annotations: [] };
		if (this.#isRunning) this.#enqueue(submission);
		else this.#start(submission);
	}

	/** Stops the run and the background work it left behind. */
	async abort() {
		const run = this.#active;
		// It may have reached the server all the same, so the stop still goes out.
		if (run?.unsent) this.#takeBack(run.unsent);
		run?.controller?.cancel();
		this.#finish("aborted");
		// No event of the stopped run counts any more, but its end is still to be loaded.
		const stopped: ActiveRun = { startedAt: Date.now() };
		this.#active = stopped;
		for (let attempt = 1; ; attempt += 1) {
			try {
				await this.#client.runs.abort(this.sessionId);
				break;
			} catch (error) {
				const isLast = attempt >= STOP_ATTEMPTS || !(error instanceof NetworkError);
				if (this.#active !== stopped || this.#isClosed) return;
				if (isLast) {
					this.#active = undefined;
					this.#fail("The server could not be reached to stop this run, so it may still be going.");
					return this.refresh();
				}
				await this.#sleep(250 * 2 ** attempt).catch(() => {});
			}
		}
		await this.#settle(stopped);
	}

	/** Answers a question; a skippable one also takes an empty answer. */
	async answer(requestId: string, answer: string | string[]) {
		const question = this.#question.get();
		if (question?.requestId !== requestId) return;
		const isBlank = typeof answer === "string" ? !answer.trim() : !answer.length;
		if (isBlank && !question.skippable) return;
		this.#answered.add(requestId);
		this.#setQuestion(undefined);
		this.#transcript.unpause();
		this.dismissError();
		if (answer === "Approve" && question.question.includes("Full Access")) {
			this.settings.noteApprovalMode("full-access");
		}
		try {
			await this.#client.runs.answer(this.sessionId, requestId, answer);
			if (!this.#isRunning) await this.refresh();
		} catch (error) {
			this.#answered.delete(requestId);
			if (!this.#question.get()) this.#setQuestion(question);
			this.#fail(`Unable to answer the agent question: ${errorText(error)}`);
		}
	}

	/** Runs a queued prompt now instead of after the current turn. */
	async steer(queueId: string) {
		await this.#queue.steer(queueId, () => this.#isRunning);
		if (!this.#isRunning) await this.refresh();
	}

	removeQueued = (queueId: string) => this.#queue.remove(queueId);

	/** Moves a queued prompt back into the composer. */
	async editQueued(queueId: string) {
		const card = await this.#queue.remove(queueId);
		if (card) this.composer.restore(card);
	}

	/** Stops following the chat. The run goes on at the server. */
	close() {
		if (this.#closed.signal.aborted) return;
		this.#closed.abort();
		this.#active?.controller?.cancel();
		this.#active = undefined;
		this.#transcript.dispose();
		this.composer.push();
		this.#sessions.setLocal(this.sessionId, undefined);
		this.#onClose();
	}

	/** The server can be reached again: catch up on what was missed. */
	resume() {
		this.#active?.controller?.wake();
		this.composer.push();
		if (!this.#loaded) this.#load();
		else this.refresh();
	}

	/** The chat changed on the server; `header` is how it stands now. */
	noteHeader(header: SessionHeader) {
		this.settings.apply(header);
		this.#noteLaunch(header);
		if (header.unread && header.status !== "working") this.#reportRead(true);
		if (header.status === "working") {
			if (!this.#isRunning) this.refresh();
		} else if (this.#isRunning) this.#checkEnded();
		if (header.status !== "needs_attention") {
			// While a run is followed, its own events say when the question is over.
			if (!this.#isRunning) this.#setQuestion(undefined);
		} else if (!this.#question.get()) this.#checkQuestion();
	}

	#noteLaunch({ launchState, launchKind, launchError }: SessionHeader) {
		const box = launchKind === "box";
		if (launchState === "provisioning") this.#launch.set({ state: "provisioning", box });
		else if (launchState === "failed") this.#launch.set({ state: "failed", box, error: launchError ?? "The launch failed." });
		else this.#launch.set(undefined);
	}

	/** Prompts for the next step; they are stale once the chat works again. */
	noteSuggestions(items: readonly string[]) {
		if (!this.#isRunning) this.#suggestions.set(items);
	}

	/** Loads the newest turns again and joins a run in flight; leaves a run it follows alone. */
	readonly refresh = coalesce(async () => {
		if (!this.#loaded || this.#isRunning || this.#settling) return;
		const active = this.#active;
		const page = await this.#page(PAGE_TURNS).catch(() => undefined);
		if (!page || this.#isClosed || this.#active !== active) return;
		this.#applyPage(page);
		if (page.header.status === "working") this.#attach();
		await this.refreshChanges();
	});

	readonly refreshChanges = coalesce(async () => {
		const files = await this.#client.sessions
			.changes(this.sessionId, this.#closed.signal)
			.catch(() => undefined);
		if (!files || this.#isClosed) return;
		this.#changesPartial = false;
		this.#transcript.setChanges(files);
		this.#changes.set({ files, summary: changeSummary(files) });
	});

	get #isClosed() {
		return this.#closed.signal.aborted;
	}

	get #isRunning() {
		return this.#run.get().status !== "idle";
	}

	#sleep = (ms: number) => sleep(ms, this.#closed.signal);

	#fail = (message: string) => {
		if (!this.#isClosed) this.#error.set(message);
	};

	#report = (what: string) => (error: unknown) => this.#fail(`${what}: ${errorText(error)}`);

	#page = (limit: number) =>
		this.#client.sessions.turns(this.sessionId, { limit }, this.#closed.signal);

	readonly #load = coalesce(async () => {
		const active = this.#active;
		let chat: SessionBootstrap;
		try {
			chat = await this.#client.sessions.bootstrap(this.sessionId, this.#closed.signal);
		} catch (error) {
			if (!this.#isClosed) this.#transcript.failed(error);
			return;
		}
		if (this.#isClosed) return;
		this.#loaded = true;
		const { header, changes } = chat;
		this.#sessions.upsert(header);
		this.settings.apply(header);
		this.#noteLaunch(header);
		this.#changesPartial = chat.changesPartial;
		this.#transcript.setChanges(changes);
		this.#changes.set({ files: changes, summary: chat.changeSummary });
		this.#backgroundWork.set(chat.backgroundWork);
		this.#queue.setFromServer(chat.queue);
		this.composer.adopt(chat.draft);
		this.#adoptQuestion(chat.questions);
		if (this.#active === active) {
			this.#transcript.setPage(chat);
			this.#suggestions.set(chat.suggestions);
			// A run that waits for an answer is still going.
			if (header.status === "working" || this.#question.get()) this.#attach();
		} else {
			// A prompt was sent from here since the request left, so the page does not have it.
			this.#transcript.setHistory(chat);
			if (!this.#isRunning) this.refresh();
		}
		this.#reportRead(false);
		this.#loadContext();
	});

	#applyPage(page: TurnsPage) {
		this.#sessions.upsert(page.header);
		this.settings.apply(page.header);
		this.#transcript.setPage(page);
		// A fresh page landing is seeing the newest state -
		// returning to the tab refreshes exactly this way. Report from the
		// header itself, not the list row it just replaced.
		if (page.header.unread && page.header.status !== "working") this.#reportRead(true);
	}

	#loadContext() {
		this.#client.sessions.context(this.sessionId, this.#closed.signal).then(
			(context) => this.#context.set(context),
			() => {},
		);
	}

	/** Shows a prompt at once, then sends it. */
	async #start(submission: Submission) {
		const { images } = submission;
		const prompt = this.#promptFrom(submission);
		const now = Date.now();
		const run = this.#begin(now, "sending");
		const key = this.#transcript.push({
			...resolveDisplay(prompt.prompt, submission.contextFiles),
			content: prompt.prompt,
			contextFiles: submission.contextFiles,
			attachments: images.map(inlineImage),
			annotations: submission.annotations,
			createdAt: now,
			approvalMode: prompt.approvalMode,
		});
		run.unsent = { submission, key };
		this.#setQuestion(undefined);
		this.#suggestions.set([]);
		// Sending brings a settled or snoozed chat back.
		this.#sessions.patch(this.sessionId, { settledAt: undefined, snoozedUntil: undefined });
		prompt.attachments = await pictures(images);
		if (this.#active !== run) return;
		const outcome = await this.#follow(run, prompt);
		if (outcome?.type !== "notSent") return;
		this.#finish("error");
		this.#unsent = { prompt, images };
		this.#failUnsent(outcome.error, this.#takeBack(run.unsent));
	}

	/** Moves a message from the transcript back into the composer. */
	#takeBack({ submission, key }: { submission: Submission; key: string }): boolean {
		const isBack = this.composer.putBack(submission);
		// With nowhere to put the text back, the bubble keeps it.
		if (isBack || !submission.state) this.#transcript.removeUnsent(key);
		return isBack;
	}

	#failUnsent(error: unknown, isBack: boolean) {
		const where = isBack ? " It is back in the message box." : "";
		this.#fail(`Message not sent.${where} (${errorText(error)})`);
	}

	async #enqueue(submission: Submission) {
		const { images } = submission;
		const prompt = this.#promptFrom(submission);
		prompt.attachments = images.length ? images.map(inlineImage) : undefined;
		const { id, sent } = this.#queue.add(prompt, pictures(images));
		try {
			await sent;
			// The run may have ended meanwhile, and the prompt then started one of its own.
			if (!this.#isRunning) await this.refresh();
		} catch (error) {
			const isBack = this.composer.putBack(submission);
			if (isBack) this.#queue.drop(id);
			this.#unsent = { prompt, images };
			this.#failUnsent(error, isBack);
		}
	}

	async #steerWith(submission: Submission) {
		const prompt = this.#promptFrom(submission);
		prompt.attachments = await pictures(submission.images);
		try {
			await this.#client.runs.steer(this.sessionId, prompt);
		} catch (error) {
			this.composer.putBack(submission);
			this.#fail(`Unable to steer run: ${errorText(error)}`);
		}
	}

	#promptFrom({ prompt, contextFiles, images, annotations }: Submission): RunPrompt {
		const { model, approvalMode, thinkingLevel } = this.settings.value.get();
		const next: RunPrompt = {
			prompt,
			contextFiles: contextFiles.length ? contextFiles : undefined,
			annotations: annotations.length ? annotations : undefined,
			modelId: model?.modelId,
			provider: model?.provider,
			approvalMode,
			thinkingLevel,
		};
		const unsent = this.#unsent;
		this.#unsent = undefined;
		next.clientMessageId =
			unsent && isSamePrompt(unsent, { prompt: next, images })
				? unsent.prompt.clientMessageId
				: crypto.randomUUID();
		return next;
	}

	#attach() {
		const startedAt = this.#transcript.lastStartedAt ?? Date.now();
		this.#follow(this.#begin(startedAt, "working"));
	}

	#begin(startedAt: number, status: "sending" | "working"): ActiveRun {
		this.#active?.controller?.cancel();
		const run: ActiveRun = { startedAt };
		this.#active = run;
		this.#settling = false;
		this.#transcript.begin(startedAt);
		this.#setRun({ status, startedAt });
		return run;
	}

	/** Follows a run to its end. Returns nothing when another run took its place. */
	async #follow(run: ActiveRun, prompt?: RunPrompt) {
		const isCurrent = () => this.#active === run && !this.#isClosed;
		run.controller = new RunController(
			this.#client.runs,
			this.sessionId,
			{
				accepted: () => {
					run.unsent = undefined;
					if (isCurrent()) this.#setRun({ status: "working", startedAt: run.startedAt });
				},
				event: (event) => {
					if (isCurrent()) this.#apply(run, event);
				},
				reconnecting: (value) => {
					if (!isCurrent() || !this.#isRunning) return;
					this.#setRun({
						status: value ? "reconnecting" : "working",
						startedAt: run.startedAt,
					});
				},
				reload: async (signal) => {
					const page = await this.#client.sessions.turns(
						this.sessionId,
						{ limit: PAGE_TURNS },
						signal,
					);
					if (isCurrent()) this.#applyPage(page);
				},
			},
			prompt,
		);
		const outcome = await run.controller.outcome;
		if (!isCurrent()) return undefined;
		if (outcome.type === "ended") await this.#settle(run);
		else if (outcome.type === "lost") {
			this.#settling = false;
			this.#finish("error");
			this.#fail(`Lost touch with the run: ${errorText(outcome.error)}`);
		}
		return outcome;
	}

	/** Brings the chat in line with what the server saved for a finished run. */
	async #settle(run: ActiveRun) {
		const isCurrent = () => this.#active === run && !this.#isClosed;
		this.#settling = true;
		try {
			const page = await this.#client.sessions.settledTurns(this.sessionId, 1, this.#closed.signal);
			if (!isCurrent()) return;
			if (page.header.status === "working") {
				this.#setRun({ status: "working", startedAt: run.startedAt });
				this.#fail(
					"The server is still completing this run. Use Stop before sending another prompt.",
				);
				return;
			}
			this.#finish();
			this.#sessions.upsert(page.header);
			this.settings.apply(page.header);
			// The sessionEnd timer covers the streamed path; this covers endings
			// that never delivered one to this client.
			if (page.header.unread && page.header.status !== "working") this.#reportRead(true);
			if (!this.#transcript.adopt(page)) {
				const full = await this.#page(PAGE_TURNS);
				if (!isCurrent()) return;
				this.#transcript.setPage(full);
			}
		} catch {
			// The turns that were streamed stay on screen as they are.
			if (isCurrent()) this.#finish();
		} finally {
			if (this.#active === run) this.#settling = false;
		}
		if (!isCurrent()) return;
		// Another run began while this one was being settled.
		if (this.#sessions.find(this.sessionId)?.status === "working") return this.refresh();
		await this.refreshChanges();
		if (this.#backgroundWork.get().some(({ status }) => status === "running")) {
			const work = await this.#client.runs
				.backgroundWork(this.sessionId, this.#closed.signal)
				.catch(() => undefined);
			if (work) this.#backgroundWork.set(work);
		}
	}

	#setRun(state: RunState) {
		this.#run.set(state);
		this.#showActivity();
	}

	#setQuestion(question: PendingQuestion | undefined) {
		this.#question.set(question);
		this.#showActivity();
	}

	/** Tells the sidebar about the run before the server's own status arrives there. */
	#showActivity() {
		const run = this.#run.get();
		const waiting = this.#question.get() !== undefined;
		const runningSince = run.status === "idle" ? undefined : run.startedAt;
		this.#sessions.setLocal(
			this.sessionId,
			waiting || runningSince !== undefined ? { waiting, runningSince } : undefined,
		);
	}

	#finish(status?: "aborted" | "error") {
		this.#transcript.finish(status);
		this.#setQuestion(undefined);
		this.#setRun(IDLE);
	}

	#apply(run: ActiveRun, event: RunEvent) {
		const transcript = this.#transcript;
		switch (event.type) {
			case "sessionStart":
				this.#suggestions.set([]);
				if (event.elapsedMs !== undefined && event.elapsedMs >= 0) {
					run.startedAt = Date.now() - event.elapsedMs;
				}
				transcript.begin(run.startedAt);
				this.#setRun({ status: "working", startedAt: run.startedAt });
				break;
			case "turnStart":
				// A prompt sent from here is on screen already; one from the queue or another device is not.
				if (!event.user && event.source === undefined) break;
				if (transcript.endsWith(event.prompt, event.source)) {
					// Our optimistic prompt is on screen; stamp the server's id on
					// it so this turn's file changes attach without a reload.
					transcript.stampLastUserId(event.userMessageId);
					break;
				}
				transcript.push({
					...(event.user ?? {
						...resolveDisplay(event.prompt, []),
						content: event.prompt,
						contextFiles: [],
						attachments: [],
						annotations: [],
					}),
					source: event.source ?? event.user?.source,
					id: event.userMessageId ?? event.user?.id,
					createdAt: Date.now(),
				});
				transcript.begin(Date.now());
				break;
			case "text":
				transcript.appendText(event.text);
				break;
			case "thinking":
				transcript.appendThinking(event.text);
				break;
			case "toolCallPreview":
				transcript.previewCall(event.call);
				break;
			case "modelStreamEnd":
				if (event.message) transcript.finishStep(event.message);
				break;
			case "toolExecutionStart":
				transcript.startCalls(event.calls);
				break;
			case "toolResults":
				transcript.addResults(event.results);
				break;
			case "askQuestion":
				this.#setQuestion(event.question);
				transcript.pause();
				break;
			case "questionResolved":
				if (this.#question.get()?.requestId !== event.requestId) break;
				this.#setQuestion(undefined);
				transcript.unpause();
				break;
			case "turnEnd":
				this.#setQuestion(undefined);
				break;
			case "compaction":
				transcript.pushWake(event.summary.trim() || "Context compacted");
				break;
			case "backgroundWorkContinue":
				transcript.pushWake(event.message);
				break;
			case "subagentStart":
			case "subagentActivity":
			case "subagentEnd":
				this.#subagents.update((list) => updateSubagents(list, event));
				break;
			case "backgroundWork":
				this.#backgroundWork.update((list) =>
					list.some(({ id }) => id === event.work.id)
						? list.map((work) => (work.id === event.work.id ? event.work : work))
						: [...list, event.work],
				);
				break;
			case "sessionEnd":
				// A queued prompt goes on in the same stream.
				if (!this.#queue.isEmpty) {
					this.#setQuestion(undefined);
					break;
				}
				this.#finish();
				this.#settling = true;
				this.#subagents.set([]);
				this.#sleep(READ_AFTER_FINISH_MS).then(
					() => this.#reportRead(true),
					() => {},
				);
				break;
			case "titleUpdated":
				this.#sessions.patch(this.sessionId, { title: event.title, titlePending: false });
				break;
			case "approvalModeUpdated":
				this.settings.noteApprovalMode(event.approvalMode);
				break;
			case "queueUpdated":
				this.#queue.setFromServer(event.queue);
				if (!event.drained) break;
				// The prompt that just left the queue is a new turn with its own clock.
				run.startedAt = Date.now();
				transcript.begin(run.startedAt);
				this.#setRun({ status: "working", startedAt: run.startedAt });
				break;
			case "context":
				this.#context.set(event.context);
				break;
			case "error": {
				const message = event.message.trim();
				const aborted = ABORT_TEXT.test(message);
				this.#finish(aborted ? "aborted" : "error");
				if (message && !aborted) this.#fail(`Agent run failed: ${message}`);
				break;
			}
		}
	}

	#adoptQuestion(questions: readonly PendingQuestion[]) {
		this.#setQuestion(questions.find(({ requestId }) => !this.#answered.has(requestId)));
	}

	/** The chat waits for an answer, but no question arrived here. */
	#checkQuestion = coalesce(async () => {
		await this.#sleep(QUESTION_GRACE_MS).catch(() => {});
		if (this.#isClosed || this.#question.get()) return;
		const chat = await this.#client.sessions
			.bootstrap(this.sessionId, this.#closed.signal)
			.catch(() => undefined);
		if (chat && !this.#isClosed && !this.#question.get()) this.#adoptQuestion(chat.questions);
	});

	/** The server says the run is over while this client still follows it. */
	#checkEnded = coalesce(async () => {
		const run = this.#active;
		if (!run || Date.now() - run.startedAt < ENDED_MIN_AGE_MS) return;
		await this.#sleep(ENDED_GRACE_MS).catch(() => {});
		const isStillRunning = () => this.#active === run && this.#isRunning && !this.#isClosed;
		if (!isStillRunning()) return;
		const chat = await this.#client.sessions
			.bootstrap(this.sessionId, this.#closed.signal)
			.catch(() => undefined);
		if (!chat || !isStillRunning()) return;
		if (chat.header.status === "working" || chat.questions.length) return;
		run.controller?.cancel();
		this.#finish();
		this.#applyPage(chat);
	});

	/** Clears the unread mark on every device. `force` skips asking whether there is one. */
	#reportRead(force: boolean) {
		const item = this.#sessions.find(this.sessionId);
		if (typeof document !== "undefined" && document.hidden) return;
		if (this.#isClosed) return;
		if (!force && !(item && needsReadReport(item))) return;
		const isOver = item?.status === "needs_attention" && !this.#isRunning && !this.#question.get();
		const before = item ? { unread: item.unread, status: item.status } : undefined;
		this.#sessions.patch(this.sessionId, { unread: false, ...(isOver && { status: "done" }) });
		this.#client.sessions.markRead(this.sessionId).then(
			(header) => header && this.#sessions.upsert(header),
			// Put the dot back: cleared locally, the needs-report gate would
			// block the next return from retrying, and no list reload reports.
			() => {
				if (!before) return;
				const now = this.#sessions.find(this.sessionId);
				this.#sessions.patch(this.sessionId, {
					unread: before.unread,
					...(isOver && now?.status === "done" && { status: before.status }),
				});
			},
		);
	}
}

async function pictures(images: readonly StagedImage[]): Promise<ImageAttachment[] | undefined> {
	return images.length ? attachmentsOf(images) : undefined;
}

type Sendable = { prompt: RunPrompt; images: readonly StagedImage[] };

function isSamePrompt(a: Sendable, b: Sendable) {
	const text = ({ clientMessageId: _id, attachments: _pictures, ...rest }: RunPrompt) =>
		JSON.stringify(rest);
	return (
		text(a.prompt) === text(b.prompt) &&
		a.images.length === b.images.length &&
		a.images.every(({ data }, index) => data === b.images[index].data)
	);
}
