import type { KeyValueStorage } from "$lib/core/account.ts";
import { type Readable, Store } from "$lib/core/store.ts";

/** What one pane shows. A pane holds a single view and has no tabs: opening a chat replaces the view. */
export type PaneView = { kind: "chat"; sessionId: string };

export type LayoutState = {
	view?: PaneView;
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
		let saved: { sidebarHidden?: unknown; serverId?: unknown; sessionId?: unknown } = {};
		try {
			saved = JSON.parse(storage.getItem(KEY) ?? "{}");
		} catch {
			// An unreadable saved layout is the same as none.
		}
		const text = (value: unknown) => (typeof value === "string" && value ? value : undefined);
		const serverId = text(saved.serverId);
		const sessionId = text(saved.sessionId);
		this.#state = new Store<LayoutState>({
			creating: false,
			sidebarHidden: saved.sidebarHidden === true,
			serverId,
			// A chat belongs to the server it was saved with.
			view: serverId && sessionId ? { kind: "chat", sessionId } : undefined,
		});
	}

	get state(): Readable<LayoutState> {
		return this.#state;
	}

	openChat = (sessionId: string) => {
		this.#set({ view: { kind: "chat", sessionId }, creating: false });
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
		const { view } = this.#state.get();
		if (view?.kind === "chat" && view.sessionId === sessionId) this.close();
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
		const { sidebarHidden, serverId, view } = this.#state.get();
		this.#storage.setItem(KEY, JSON.stringify({ sidebarHidden, serverId, sessionId: view?.sessionId }));
	}

	#set(change: Partial<LayoutState>) {
		this.#state.update((state) => ({ ...state, ...change }));
	}
}
