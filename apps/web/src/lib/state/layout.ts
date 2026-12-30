import type { KeyValueStorage } from "$lib/core/account.ts";
import { type Readable, Store } from "$lib/core/store.ts";

/** What one pane shows: a chat, or one of the working surfaces. */
export type PaneView =
	| { kind: "chat"; sessionId: string; cwd?: string }
	| { kind: "terminal" | "files" | "changes"; cwd?: string };

export type LayoutState = {
	view?: PaneView;
	/** The chat to come back to when a working surface is showing. */
	lastChatId?: string;
	/** The new-chat card is up. */
	creating: boolean;
	sidebarHidden: boolean;
	/** The server the user picked; none until they do. */
	serverId?: string;
};

const KEY = "console.layout";

/**
 * What the window shows: the open chat, the new-chat card and the sidebar. It lives here, not in a
 * component, so the sidebar, the title bar and the shortcuts all read and change the same thing.
 */
export class Layout {
	readonly #storage: KeyValueStorage;
	readonly #state: Store<LayoutState>;

	constructor(storage: KeyValueStorage) {
		this.#storage = storage;
		let saved: { sidebarHidden?: unknown; serverId?: unknown; sessionId?: unknown; lastChatId?: unknown; view?: unknown } = {};
		try {
			saved = JSON.parse(storage.getItem(KEY) ?? "{}");
		} catch {
			// An unreadable saved layout is the same as none.
		}
		const text = (value: unknown) => (typeof value === "string" && value ? value : undefined);
		const serverId = text(saved.serverId);
		const sessionId = text(saved.sessionId);
		// A chat belongs to the server it was saved with; a working surface keeps its project.
		const savedView = saved.view && typeof saved.view === "object" ? (saved.view as PaneView) : undefined;
		const view = serverId
			? sessionId
				? { kind: "chat" as const, sessionId, cwd: savedView?.cwd }
				: savedView && savedView.kind !== "chat"
					? savedView
					: undefined
			: undefined;
		this.#state = new Store<LayoutState>({
			creating: false,
			sidebarHidden: saved.sidebarHidden === true,
			serverId,
			view,
			lastChatId: text(saved.lastChatId),
		});
	}

	get state(): Readable<LayoutState> {
		return this.#state;
	}

	openChat = (sessionId: string, cwd?: string) => {
		if (!sessionId) return;
		this.#set({ view: { kind: "chat", sessionId, cwd }, lastChatId: sessionId, creating: false });
		this.#save();
	};

	/** Opens one of the working surfaces, keeping the project it had. */
	openView = (kind: "terminal" | "files" | "changes", cwd?: string) => {
		const previous = this.#state.get();
		this.#set({
			view: { kind, cwd: cwd ?? previous.view?.cwd },
			lastChatId: previous.view?.kind === "chat" ? previous.view.sessionId : previous.lastChatId,
			creating: false,
		});
		this.#save();
	};

	/** Names the project the shown view works on. */
	setCwd = (cwd: string) => {
		const view = this.#state.get().view;
		if (!view) return;
		this.#set({ view: { ...view, cwd } });
		this.#save();
	};

	/** Leaves the chat shown, for one that was deleted. */
	close = () => {
		this.#set({ view: undefined });
		this.#save();
	};

	/** Moves to another server, which shows no chat until one is opened. */
	selectServer = (serverId: string) => {
		this.#set({ serverId, view: undefined, creating: false });
		this.#save();
	};


	closeIf(sessionId: string) {
		const { view, lastChatId } = this.#state.get();
		if (view?.kind === "chat" && view.sessionId === sessionId) this.close();
		if (lastChatId === sessionId) this.#set({ lastChatId: undefined });
	}

	startCreating = () => this.#set({ creating: true });

	stopCreating = () => this.#set({ creating: false });

	toggleSidebar = () => this.#setHidden(!this.#state.get().sidebarHidden);

	setSidebarHidden = (hidden: boolean) => this.#setHidden(hidden);

	#setHidden(sidebarHidden: boolean) {
		this.#set({ sidebarHidden });
		this.#save();
	}

	#save() {
		const { sidebarHidden, serverId, view, lastChatId } = this.#state.get();
		this.#storage.setItem(
			KEY,
			JSON.stringify({
				sidebarHidden,
				serverId,
				sessionId: view?.kind === "chat" ? view.sessionId : undefined,
				lastChatId,
				view,
			}),
		);
	}

	#set(change: Partial<LayoutState>) {
		this.#state.update((state) => ({ ...state, ...change }));
	}
}
