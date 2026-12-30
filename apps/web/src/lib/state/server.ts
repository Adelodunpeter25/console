import type { ServerClient } from "$lib/core/client.ts";
import type { Connections } from "$lib/core/connections.ts";
import { errorText } from "$lib/core/errors.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import { decode } from "$lib/core/types/common.ts";
import type { BusEvent, RunPrompt } from "$lib/core/types/events.ts";
import { type Notification, notificationFrom } from "$lib/core/types/notification.ts";
import {
	type CreateSession,
	type SessionHeader,
	sessionHeaderFrom,
} from "$lib/core/types/session.ts";
import { type SavedPrompt, savedPromptFrom } from "$lib/core/types/prompt.ts";
import { PromptSchema } from "$lib/gen/console/v1/prompt_pb";
import { SessionHeaderSchema } from "$lib/gen/console/v1/session_pb";
import { earliestCursor } from "$lib/shared/cursors.ts";
import { isOwnOrigin, messageSessionId } from "$lib/shared/realtime.ts";
import { Catalog } from "./catalog.ts";
import { ChatController } from "./chat.ts";
import { coalesce } from "./coalesce.ts";
import { Dictation } from "./dictation.ts";
import { EventBus } from "./event-bus.ts";
import { NewChat } from "./new-chat.ts";
import { Sessions } from "./sessions.ts";
import { TerminalShells } from "./terminal.ts";

export type ServerOptions = {
	id: string;
	client: ServerClient;
	connections: Connections;
	/** When the token in use ends. */
	tokenEndsAt(): number | undefined;
	/** The id the server knows this sign-in by. */
	deviceId: string;
};

/**
 * One server in use: its chats, its models and one stream of its changes. A
 * browser opens about six connections to an HTTP/1.1 address, and each open
 * chat with a run takes one more, so close chats that leave the screen.
 */
export class ServerHandle {
	readonly id: string;
	/** Plain requests, for what needs no state here: usage, diffs, pictures, the trash. */
	readonly client: ServerClient;
	/** The sidebar, with the actions of its rows. */
	readonly sessions: Sessions;
	readonly catalog: Catalog;
	/** The shells of the terminal pane, one per project. */
	readonly terminals: TerminalShells;
	/** The mic of the composers; one take at a time. */
	readonly dictation: Dictation;
	readonly #options: ServerOptions;
	readonly #bus: EventBus;
	readonly #chats = new Map<string, ChatController>();
	#newChat?: NewChat;
	readonly #prompts = new Store<readonly SavedPrompt[]>([]);
	readonly #notification = new Store<Notification | undefined>(undefined);
	readonly #error = new Store<string | undefined>(undefined);
	/** The stream was down, so requests may have failed since it was last up. */
	#wasDown = true;

	constructor(options: ServerOptions) {
		const { id, client, connections, tokenEndsAt } = options;
		this.id = id;
		this.client = client;
		this.#options = options;
		this.sessions = new Sessions(client.sessions, (message) => this.#error.set(message));
		this.catalog = new Catalog(client.providers);
		this.terminals = new TerminalShells(client.terminals);
		this.dictation = new Dictation(client.stt);
		void this.dictation.refresh();
		this.#bus = new EventBus(client.events, {
			load: (signal) => this.#loadLists(signal),
			reset: () => {
				this.#reload();
				for (const chat of this.#chats.values()) {
					chat.refresh();
					chat.refreshChanges();
					chat.composer.pull();
				}
			},
			event: (event) => this.#apply(event),
			connected: () => {
				connections.markOnline(id);
				this.#catchUp();
			},
			failed: (error) => {
				this.#wasDown = true;
				connections.noteFailure(id, error);
			},
			lost: () => {
				this.#wasDown = true;
				connections.noteLost(id);
			},
			tokenEndsAt,
		});
		this.#bus.start();
	}

	/** The saved prompts of the server, oldest first; chats show the enabled ones as chips. */
	get savedPrompts(): Readable<readonly SavedPrompt[]> {
		return this.#prompts;
	}

	/** The latest thing to tell the user about, also for chats that are not open. */
	get notification(): Readable<Notification | undefined> {
		return this.#notification;
	}

	/** The last sidebar action that failed. */
	get error(): Readable<string | undefined> {
		return this.#error;
	}

	dismissError = () => this.#error.set(undefined);

	/** The card that starts a chat; it keeps what was written until a chat is started from it. */
	get newChat(): NewChat {
		this.#newChat ??= new NewChat(this);
		return this.#newChat;
	}

	/** The controller of a chat, the same one until it is closed. */
	openChat(sessionId: string): ChatController {
		const open = this.#chats.get(sessionId);
		if (open) return open;
		const chat = new ChatController({
			sessionId,
			prompts: this.#prompts,
			client: this.client,
			sessions: this.sessions,
			catalog: this.catalog,
			onClose: () => this.#chats.delete(sessionId),
		});
		this.#chats.set(sessionId, chat);
		return chat;
	}

	/** Creates an empty chat. */
	createChat = (session: CreateSession) => this.#added(this.client.sessions.create(session));

	/** Creates a chat that starts with a prompt; a lost reply does not make a second one. */
	startChat = (session: CreateSession, prompt: RunPrompt) =>
		this.#added(this.client.sessions.launch(session, prompt));

	/** Creates a chat in a fresh worktree or a private copy of the project, and starts its prompt there. */
	startProvisionedChat = (
		session: CreateSession,
		prompt: RunPrompt,
		kind: Parameters<ServerClient["sessions"]["launchProvisioned"]>[2],
	) => this.#added(this.client.sessions.launchProvisioned(session, prompt, kind));

	/** Creates a chat with another one's history up to and including a message. */
	forkChat = (sessionId: string, messageId: string) =>
		this.#added(this.client.sessions.fork(sessionId, messageId));

	/** The network may be back, or the tab visible again: refresh open chats
	 * at once, which also reports a run that finished while away as read. */
	wake() {
		this.#bus.wake();
		for (const chat of this.#chats.values()) chat.resume();
	}

	close() {
		this.#bus.stop();
		for (const chat of [...this.#chats.values()]) chat.close();
		this.sessions.dispose();
	}

	async #added(request: Promise<SessionHeader>) {
		const header = await request;
		this.sessions.upsert(header);
		return header;
	}

	readonly #loadScheduled = coalesce(async () => {
		const [automations, webhooks] = await Promise.all([
			this.client.automation.automationChats().catch(() => undefined),
			this.client.automation.webhookChats().catch(() => undefined),
		]);
		if (automations) this.sessions.setAutomations(automations);
		if (webhooks) this.sessions.setWebhooks(webhooks);
	});

	async #loadLists(signal?: AbortSignal): Promise<bigint | undefined> {
		const [{ items, seq, hasMore }, projects] = await Promise.all([
			this.client.sessions.list({}, signal),
			this.client.projects.list({ signal }),
		]);
		void this.#loadScheduled();
		this.sessions.setProjects(projects.items);
		this.sessions.setList(items, hasMore);
		return earliestCursor(seq, projects.seq);
	}

	readonly #reload = coalesce(async () => {
		// The stream is up, so the next change or drop brings another chance.
		await this.#loadLists().catch((error) => this.#error.set(errorText(error)));
		await this.#loadDrafts();
		await this.#loadPrompts();
	});

	readonly #loadPrompts = coalesce(async () => {
		const list = await this.client.prompts.list().catch(() => undefined);
		if (list) this.#prompts.set(list);
	});

	readonly #loadDrafts = coalesce(async () => {
		const ids = await this.client.drafts.list().catch(() => undefined);
		if (ids) this.sessions.setDrafts(ids);
	});

	/** Runs once each time the server becomes reachable. */
	#catchUp() {
		if (!this.#wasDown) return;
		this.#wasDown = false;
		this.catalog.load();
		this.#loadDrafts();
		this.#loadPrompts();
		// Asked now, because a send that needs the answer is one that just failed.
		this.client.runs.supportsResend().catch(() => {});
		for (const chat of this.#chats.values()) chat.resume();
	}

	#apply({ entity, id, op, data, origin }: BusEvent) {
		switch (entity) {
			case "session": {
				if (op === "deleted") {
					this.sessions.remove(id);
					break;
				}
				const header = data && headerFrom(data);
				if (header && header.id === id) {
					if (this.sessions.upsert(header)) this.#chats.get(id)?.noteHeader(header);
				} else {
					// No usable payload rode along; ask for the header itself rather
					// than dropping the change (a finished run lost this way stayed
					// unread on screen even while being watched).
					void this.#fetchHeader(id);
				}
				break;
			}
			case "message": {
				const sessionId = data && messageSessionId(data);
				if (sessionId) this.#chats.get(sessionId)?.refresh();
				break;
			}
			case "session_file_changes":
				this.#chats.get(id)?.refreshChanges();
				break;
			case "project":
				this.#reload();
				break;
			case "prompt":
				this.#applyPrompt(id, op, data);
				break;
			case "automation":
			case "webhook":
				void this.#loadScheduled();
				break;
			case "draft":
				this.#loadDrafts();
				// The echo of what is being typed here must not replace it.
				if (!isOwnOrigin(origin, this.#options.deviceId)) this.#chats.get(id)?.composer.pull();
				break;
			case "notification":
				if (data) this.#notify(data);
				break;
		}
	}

	#applyPrompt(id: string, op: string, data?: string) {
		const rest = this.#prompts.get().filter((prompt) => prompt.id !== id);
		if (op === "deleted") return this.#prompts.set(rest);
		if (!data) return void this.#loadPrompts();
		try {
			const next = savedPromptFrom(decode(PromptSchema, JSON.parse(data)));
			this.#prompts.set([...rest, next].sort((a, b) => a.createdAt - b.createdAt || a.name.localeCompare(b.name)));
		} catch (error) {
			console.warn("Skipping a prompt event that could not be read", error);
		}
	}

	#notify(data: string) {
		let notification: Notification;
		try {
			notification = notificationFrom(data);
		} catch (error) {
			console.warn("Skipping a notification that could not be read", error);
			return;
		}
		if (notification.kind === "suggestions") {
			this.#chats.get(notification.sessionId)?.noteSuggestions(notification.items);
		} else if (notification.kind === "session_deleted") {
			this.sessions.remove(notification.sessionId);
		} else if (notification.kind === "read_state") {
			// Another device read or unread this chat: follow its header
			// instead of toasting. For the open chat, noteHeader re-reports
			// a chat that is unread here but shown here.
			void this.#fetchHeader(notification.sessionId);
		} else {
			this.#notification.set(notification);
		}
	}

	/** Fetches one chat header and adopts it, telling its open chat. */
	async #fetchHeader(id: string) {
		const header = await this.client.sessions.header(id).catch(() => undefined);
		if (header && header.id === id && this.sessions.upsert(header))
			this.#chats.get(id)?.noteHeader(header);
	}
}

function headerFrom(data: string): SessionHeader | undefined {
	try {
		return sessionHeaderFrom(decode(SessionHeaderSchema, JSON.parse(data)));
	} catch (error) {
		console.warn("Skipping a session event that could not be read", error);
		return undefined;
	}
}
