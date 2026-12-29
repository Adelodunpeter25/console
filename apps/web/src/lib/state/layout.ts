import type { KeyValueStorage } from "$lib/core/account.ts";
import { type Readable, Store } from "$lib/core/store.ts";

/** What one pane shows. A pane holds a single view and has no tabs: opening a chat replaces the view. */
export type PaneView = { kind: "chat"; sessionId: string };

export type LayoutState = {
	view?: PaneView;
	/** The new-chat card is up. */
	creating: boolean;
	sidebarHidden: boolean;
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
		let hidden = false;
		try {
			hidden = JSON.parse(storage.getItem(KEY) ?? "{}").sidebarHidden === true;
		} catch {
			// An unreadable saved layout is the same as none.
		}
		this.#state = new Store<LayoutState>({ creating: false, sidebarHidden: hidden });
	}

	get state(): Readable<LayoutState> {
		return this.#state;
	}

	openChat = (sessionId: string) => this.#set({ view: { kind: "chat", sessionId }, creating: false });

	/** Leaves the chat shown, for one that was deleted or whose server was switched. */
	close = () => this.#set({ view: undefined });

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
		this.#storage.setItem(KEY, JSON.stringify({ sidebarHidden }));
	}

	#set(change: Partial<LayoutState>) {
		this.#state.update((state) => ({ ...state, ...change }));
	}
}
