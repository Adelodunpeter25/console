import { errorText } from "$lib/core/errors.ts";
import type { SessionService } from "$lib/core/services/session.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import type {
	AssistantMessage,
	AssistantPart,
	ToolCall,
	ToolResult,
	UserMessage,
} from "$lib/core/types/agent.ts";
import type { ActivityEvent, RunStatus, Turn, TurnRun } from "$lib/core/types/chat.ts";
import type { ToolCallPreview } from "$lib/core/types/events.ts";
import type { FileChange, TurnsPage } from "$lib/core/types/session.ts";

const OLDER_PAGE_TURNS = 10;
/** After a failed page, wait before the next try, so scrolling does not hammer a server that is down. */
const OLDER_RETRY_MS = 5000;
/** Streamed text can arrive many times per frame; one update per interval is enough. */
const TEXT_INTERVAL_MS = 33;

export type TurnView = Turn & {
	/** Stays the same when the server's copy replaces a turn that was streamed here. */
	key: string;
	/** The reply being streamed right now; empty on every turn but the last. */
	live: readonly AssistantPart[];
	/** Files changed since the last prompt, on the turn that holds the final reply. */
	changes: readonly FileChange[];
};

export type TranscriptView = {
	/** Oldest first. */
	turns: readonly TurnView[];
	/** The first page has not arrived yet. */
	loading: boolean;
	/** Why the first page could not be loaded. */
	error?: string;
	hasMore: boolean;
	loadingOlder: boolean;
};

type Entry = { key: string; turn: Turn };

type ToolCallEvent = Extract<ActivityEvent, { type: "toolCall" }>;

const NONE: readonly never[] = [];

/** One chat's turns: the pages the server saved, with the current run built on top as it streams. */
export class Transcript {
	readonly #sessions: SessionService;
	readonly #sessionId: string;
	readonly #view = new Store<TranscriptView>({
		turns: [],
		loading: true,
		hasMore: false,
		loadingOlder: false,
	});
	#entries: Entry[] = [];
	#live: AssistantPart[] = [];
	/** Results that arrived before their call. */
	readonly #results = new Map<string, ToolResult>();
	#changes = new Map<string, FileChange[]>();
	/** When the run being streamed began; unset while nothing runs. */
	#runningSince?: number;
	#olderCursor?: number;
	#olderLoad?: Promise<boolean>;
	#olderRetryAt = 0;
	#localKeys = 0;
	#publishTimer?: ReturnType<typeof setTimeout>;

	constructor(sessions: SessionService, sessionId: string) {
		this.#sessions = sessions;
		this.#sessionId = sessionId;
	}

	get view(): Readable<TranscriptView> {
		return this.#view;
	}

	/** Prompts a person wrote in the loaded turns, oldest first. */
	get prompts(): string[] {
		return this.#entries.flatMap(({ turn: { user } }) =>
			user && !user.source && user.content.trim() ? [user.content] : [],
		);
	}

	/** When the newest turn began. */
	get lastStartedAt(): number | undefined {
		const turn = this.#entries.at(-1)?.turn;
		return turn?.run?.startedAt ?? turn?.createdAt;
	}

	/** Loading the chat failed. Turns already shown stay. */
	failed(error: unknown) {
		this.#publish({ loading: false, error: errorText(error) });
	}

	/** Shows the newest page. Older pages stay when the new one connects to them. */
	setPage(page: TurnsPage) {
		this.#install(page, this.#entries, []);
	}

	/**
	 * Takes the server's copy of the turn that was just streamed. False when the two
	 * do not line up and a whole page has to be loaded.
	 */
	adopt(page: TurnsPage): boolean {
		const settled = page.turns.at(-1);
		const last = this.#entries.at(-1);
		// Without an id before it, more than one turn ran since the last load.
		if (!settled || !last || this.#entries.at(-2)?.turn.id === "") return false;
		if (!isSameTurn(last.turn, settled)) return false;
		this.setPage({ ...page, turns: [settled] });
		return true;
	}

	/**
	 * Shows a page that was asked for before a prompt was sent from here, so the
	 * prompt and what has streamed since stay below it.
	 */
	setHistory(page: TurnsPage) {
		const at = this.#entries.findIndex(({ turn }) => !turn.id);
		if (at < 0) return this.setPage(page);
		const sent = this.#entries.slice(at);
		const last = page.turns.at(-1)?.user?.content;
		const overlaps = last !== undefined && last === sent[0].turn.user?.content;
		const turns = overlaps ? page.turns.slice(0, -1) : page.turns;
		this.#install({ ...page, turns }, this.#entries.slice(0, at), sent);
	}

	/** Changed files, newest first as the server sends them. */
	setChanges(changes: readonly FileChange[]) {
		// Chips read in the order the agent touched the files.
		this.#changes = Map.groupBy(
			changes.filter((change) => change.userMessageId).toReversed(),
			(change) => change.userMessageId,
		);
		this.#publish();
	}

	/** Loads the page before the oldest turn. Resolves to whether it brought anything. */
	loadOlder(): Promise<boolean> {
		if (this.#olderLoad) return this.#olderLoad;
		const before = this.#olderCursor;
		if (before === undefined || Date.now() < this.#olderRetryAt) return Promise.resolve(false);
		const load = this.#loadOlder(before).finally(() => {
			this.#olderLoad = undefined;
			this.#publish({ loadingOlder: false });
		});
		this.#olderLoad = load;
		this.#publish({ loadingOlder: true });
		return load;
	}

	/** Adds a prompt and returns its key, by which `removeUnsent` can take it back. */
	push(user: UserMessage): string {
		return this.#pushTurn({ user, createdAt: user.createdAt ?? Date.now() });
	}

	/** Starts a turn that no person asked for. */
	pushWake(label: string) {
		this.#pushTurn({ wakeLabel: label, createdAt: Date.now() });
	}

	/** Takes back a prompt the server never accepted, unless something has answered it. */
	removeUnsent(key: string) {
		const last = this.#entries.at(-1);
		if (last?.key !== key || last.turn.id || last.turn.run || last.turn.responses.length) return;
		this.#entries = this.#entries.slice(0, -1);
		this.#publish();
	}

	/** Give the newest turn's prompt its server id, so records keyed by it
	 * (file changes) attach to the turn already on screen. */
	stampLastUserId(id: string | undefined) {
		if (!id) return;
		const entry = this.#entries.at(-1);
		if (!entry?.turn.user || entry.turn.user.id === id) return;
		entry.turn = { ...entry.turn, user: { ...entry.turn.user, id } };
		this.#publish();
	}

	/** Whether the newest turn already shows this prompt. */
	endsWith(content: string, source: string | undefined) {
		const user = this.#entries.at(-1)?.turn.user;
		return user?.content === content && user.source === source;
	}

	/** A run streams from here on; `startedAt` counts its time. */
	begin(startedAt: number) {
		this.#runningSince = startedAt;
	}

	finish(status: RunStatus = "completed") {
		this.#live = [];
		this.#closeRuns(status);
		this.#runningSince = undefined;
		this.#publish();
	}

	/** The run waits for an answer: its clock stops at the time it took so far. */
	pause() {
		const last = this.#entries.at(-1);
		if (last?.turn.run?.status !== "working") return;
		this.#editRun((run) => ({ ...run, elapsedMs: this.#elapsed(last.turn, run) }));
		this.#publish();
	}

	/** The question was answered and the clock runs again. */
	unpause() {
		if (this.#entries.at(-1)?.turn.run?.status !== "working") return;
		this.#editRun((run) => ({ ...run, elapsedMs: 0 }));
		this.#publish();
	}

	appendText(text: string) {
		this.#appendPart("text", text);
	}

	appendThinking(text: string) {
		this.#appendPart("thinking", text);
	}

	/** Names a tool call whose arguments are still being written. */
	previewCall(preview: ToolCallPreview) {
		const part: AssistantPart = { type: "toolCall", call: { ...preview, arguments: null } };
		const at = this.#live.findIndex(
			(shown) => shown.type === "toolCall" && shown.call.id === preview.id,
		);
		this.#live = at < 0 ? [...this.#live, part] : this.#live.with(at, part);
		this.#publish();
	}

	/** One model step is complete: a final reply, or activity when it called tools. */
	finishStep(message: AssistantMessage) {
		this.#live = [];
		// Frames replayed after a reconnect can repeat a reply that a reload already brought.
		const shown =
			message.id !== undefined &&
			this.#entries.some(({ turn }) => turn.responses.some(({ id }) => id === message.id));
		if (!shown) {
			if (message.parts.some((part) => part.type === "toolCall")) this.#addActivity(message.parts);
			else {
				this.#editLast((turn) => ({
					...turn,
					responses: [
						...turn.responses,
						{ ...message, createdAt: message.createdAt ?? Date.now() },
					],
				}));
			}
		}
		this.#publish();
	}

	/** Tools started running; these calls carry the full arguments. */
	startCalls(calls: readonly ToolCall[]) {
		if (!calls.length) return;
		this.#editRun((run) => ({ ...run, events: this.#withCalls(run.events, calls) }));
		this.#publish();
	}

	addResults(results: readonly ToolResult[]) {
		for (const result of results) {
			const { toolCallId } = result;
			const event = findCall(this.#entries.at(-1)?.turn, toolCallId);
			if (!event) {
				if (!this.#results.has(toolCallId)) this.#results.set(toolCallId, result);
			} else if (!event.result) {
				this.#editRun((run) => replaceCall(run, { ...event, result }));
			}
		}
		this.#publish();
	}

	/** Fetches the arguments and the result of one tool call when they were left out. */
	async loadCall(callId: string) {
		const holding = () => this.#entries.findLast(({ turn }) => findCall(turn, callId));
		const event = findCall(holding()?.turn, callId);
		if (!event) return;
		const { argumentsMessageId } = event.call;
		const resultMessageId = event.result?.omittedSize ? event.result.resultMessageId : undefined;
		const [call, result] = await Promise.all([
			argumentsMessageId && this.#sessions.toolCall(this.#sessionId, argumentsMessageId, callId),
			resultMessageId && this.#sessions.toolResult(this.#sessionId, resultMessageId, callId),
		]);
		const entry = holding();
		const current = findCall(entry?.turn, callId);
		if (!entry?.turn.run || !current || !(call || result)) return;
		const loaded = { ...current, call: call || current.call, result: result || current.result };
		this.#replace(entry, { ...entry.turn, run: replaceCall(entry.turn.run, loaded) });
		this.#publish();
	}

	/** Stops the pending update; the transcript is no longer used. */
	dispose() {
		clearTimeout(this.#publishTimer);
	}

	async #loadOlder(before: number): Promise<boolean> {
		let page: TurnsPage;
		try {
			page = await this.#sessions.turns(this.#sessionId, { limit: OLDER_PAGE_TURNS, before });
		} catch {
			this.#olderRetryAt = Date.now() + OLDER_RETRY_MS;
			return false;
		}
		// A reload replaced the turns this page would have connected to.
		if (this.#olderCursor !== before) return false;
		const known = new Set(this.#entries.map(({ turn }) => turn.id));
		const older = page.turns.filter(({ id }) => !id || !known.has(id));
		this.#entries = [...older.map((turn) => this.#entry(turn)), ...this.#entries];
		this.#olderCursor = page.hasMore ? page.nextCursor : undefined;
		return older.length > 0;
	}

	/** Puts a page between the turns before it and `after`, matching up what `shown` already holds. */
	#install(page: TurnsPage, shown: readonly Entry[], after: readonly Entry[]) {
		const unmatched = new Set(shown);
		let oldest: Entry | undefined;
		const fresh = page.turns
			.toReversed()
			.map((turn) => {
				const candidates = [...unmatched];
				oldest =
					candidates.find((entry) => turn.id !== "" && entry.turn.id === turn.id) ??
					candidates.findLast((entry) => isSameTurn(entry.turn, turn));
				if (oldest) unmatched.delete(oldest);
				return this.#entry(turn, oldest);
			})
			.reverse();
		// Where the page's oldest turn already stands, when it connects to what is shown.
		const joint = oldest ? shown.indexOf(oldest) : -1;
		if (joint > 0) this.#entries = [...shown.slice(0, joint), ...fresh, ...after];
		else {
			this.#entries = [...fresh, ...after];
			this.#olderCursor = page.hasMore ? page.nextCursor : undefined;
		}
		if (!after.length) {
			this.#live = [];
			this.#results.clear();
		}
		this.#publish({ loading: false, error: undefined });
	}

	#entry(turn: Turn, before?: Entry): Entry {
		return {
			key: before?.key ?? (turn.id || this.#localKey()),
			turn: before ? withLocalBodies(turn, before.turn) : turn,
		};
	}

	#localKey() {
		this.#localKeys += 1;
		return `local-${this.#localKeys}`;
	}

	#pushTurn(turn: Partial<Turn>): string {
		this.#closeRuns("completed");
		this.#live = [];
		this.#results.clear();
		const entry = { key: this.#localKey(), turn: { id: "", responses: [], ...turn } };
		this.#entries = [...this.#entries, entry];
		this.#publish();
		return entry.key;
	}

	#appendPart(type: "text" | "thinking", text: string) {
		const at = this.#live.findIndex((part) => part.type === type);
		const shown = this.#live[at];
		if (shown?.type === type) {
			this.#live = this.#live.with(at, { type, text: shown.text + text });
		} else {
			// Thinking comes before the text it led to, whichever arrives first.
			const textAt = this.#live.findIndex((part) => part.type === "text");
			const index = type === "thinking" && textAt >= 0 ? textAt : this.#live.length;
			this.#live = this.#live.toSpliced(index, 0, { type, text });
		}
		this.#publishTimer ??= setTimeout(() => this.#publish(), TEXT_INTERVAL_MS);
	}

	#addActivity(parts: readonly AssistantPart[]) {
		this.#editRun((run) => {
			let { events } = run;
			// A replayed step can hold text that a reload already brought.
			const replayed = parts.some(
				(part) => part.type === "toolCall" && indexOfCall(events, part.call.id) >= 0,
			);
			const shown = events;
			for (const part of parts) {
				if (part.type === "toolCall") events = this.#withCalls(events, [part.call]);
				else if (part.type !== "image" && part.text.trim()) {
					const { type, text } = part;
					if (replayed && shown.some((event) => event.type === type && event.text === text))
						continue;
					events = [...events, { type, id: `${run.id}-${type}-${events.length}`, text }];
				}
			}
			return { ...run, events };
		});
	}

	#withCalls(events: ActivityEvent[], calls: readonly ToolCall[]): ActivityEvent[] {
		const next = [...events];
		for (const call of calls) {
			const at = indexOfCall(next, call.id);
			if (at >= 0) next[at] = { ...(next[at] as ToolCallEvent), call };
			else {
				next.push({ type: "toolCall", id: call.id, call, result: this.#results.get(call.id) });
				this.#results.delete(call.id);
			}
		}
		return next;
	}

	#editLast(change: (turn: Turn) => Turn) {
		const last = this.#entries.at(-1) ?? {
			key: this.#localKey(),
			turn: { id: "", createdAt: Date.now(), responses: [] },
		};
		this.#entries = [...this.#entries.slice(0, -1), { ...last, turn: change(last.turn) }];
	}

	/** Changes the last turn's run, which starts with its first activity. */
	#editRun(change: (run: TurnRun) => TurnRun) {
		this.#editLast((turn) => {
			const run = turn.run ?? {
				id: turn.id || `live-${this.#entries.length}`,
				status: "working",
				startedAt: this.#runningSince ?? turn.createdAt,
				elapsedMs: 0,
				events: [],
			};
			return { ...turn, run: change(run) };
		});
	}

	#replace(entry: Entry, turn: Turn) {
		this.#entries = this.#entries.map((shown) => (shown === entry ? { ...entry, turn } : shown));
	}

	#closeRuns(status: RunStatus) {
		this.#entries = this.#entries.map((entry) => {
			const { turn } = entry;
			if (turn.run?.status !== "working") return entry;
			const elapsedMs = turn.run.elapsedMs || this.#elapsed(turn, turn.run);
			return { ...entry, turn: { ...turn, run: { ...turn.run, status, elapsedMs } } };
		});
	}

	#elapsed(turn: Turn, run: TurnRun) {
		const startedAt = run.startedAt ?? this.#runningSince ?? turn.createdAt;
		return startedAt === undefined ? 0 : Math.max(0, Date.now() - startedAt);
	}

	#publish(change: Partial<TranscriptView> = {}) {
		clearTimeout(this.#publishTimer);
		this.#publishTimer = undefined;
		const before = this.#view.get();
		this.#view.set({
			...before,
			hasMore: this.#olderCursor !== undefined,
			...change,
			turns: this.#turnViews(before.turns),
		});
	}

	/** Turns that did not change keep their object, so a UI can skip them. */
	#turnViews(before: readonly TurnView[]): TurnView[] {
		const shown = new Map(before.map((view) => [view.key, view]));
		const closing = new Map<string, Entry>();
		let prompt: string | undefined;
		for (const entry of this.#entries) {
			if (entry.turn.user) prompt = entry.turn.user.id;
			if (prompt !== undefined && entry.turn.responses.length) closing.set(prompt, entry);
		}
		const changesOf = new Map(
			[...closing].map(([id, entry]) => [entry, this.#changes.get(id) ?? NONE]),
		);
		return this.#entries.map((entry, index) => {
			const changes = changesOf.get(entry) ?? NONE;
			const live = index === this.#entries.length - 1 && this.#live.length ? this.#live : NONE;
			const view = { ...entry.turn, key: entry.key, live, changes };
			const last = shown.get(entry.key);
			return last && isSameView(last, view) ? last : view;
		});
	}
}

const isSameView = (a: TurnView, b: TurnView) =>
	(Object.keys(b) as (keyof TurnView)[]).every((key) => a[key] === b[key]);

/** A turn sent from here has no id until the server's copy of it arrives. */
const isSameTurn = (local: Turn, server: Turn) =>
	local.id
		? local.id === server.id
		: local.user !== undefined && local.user.content === server.user?.content;

const indexOfCall = (events: readonly ActivityEvent[], callId: string) =>
	events.findIndex((event) => event.type === "toolCall" && event.call.id === callId);

function findCall(turn: Turn | undefined, callId: string): ToolCallEvent | undefined {
	const events = turn?.run?.events ?? [];
	return events[indexOfCall(events, callId)] as ToolCallEvent | undefined;
}

const replaceCall = (run: TurnRun, event: ToolCallEvent): TurnRun => ({
	...run,
	events: run.events.with(indexOfCall(run.events, event.call.id), event),
});

/**
 * The server's copy of a turn names pictures by reference and leaves out large
 * tool bodies. The ones this client already holds stay, so nothing is fetched twice.
 */
function withLocalBodies(turn: Turn, local: Turn): Turn {
	const { user, run } = turn;
	return {
		...turn,
		user: user && {
			...user,
			attachments:
				local.user?.attachments.length === user.attachments.length
					? local.user.attachments
					: user.attachments,
			annotations:
				local.user?.annotations.length === user.annotations.length
					? local.user.annotations
					: user.annotations,
		},
		run: run && {
			...run,
			events: run.events.map((event) => {
				if (event.type !== "toolCall") return event;
				const held = findCall(local, event.call.id);
				if (!held) return event;
				return {
					...event,
					call:
						event.call.argumentsMessageId && !held.call.argumentsMessageId ? held.call : event.call,
					result:
						event.result?.omittedSize && held.result && !held.result.omittedSize
							? held.result
							: event.result,
				};
			}),
		},
	};
}
