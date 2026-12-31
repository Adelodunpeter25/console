import type { KeyValueStorage } from "$lib/core/account.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import {
	closeIfEmpty,
	closePane,
	closeTab,
	emptyWorkspace,
	insertTab,
	leafNode,
	leaves,
	moveTabToPane,
	newestChat,
	openTab,
	openWorkingTab,
	parseTree,
	resizeSplit,
	selectTab,
	serializeTree,
	splitForDrop,
	splitPane,
	tabId,
	toggleZoom,
	type WorkspaceNode,
	type WorkspaceOps,
	type WorkspaceTab,
} from "./workspace.ts";

export type LayoutState = WorkspaceOps & {
	/** The project the working tabs act on. */
	cwd?: string;
	/** The new-chat card is up. */
	creating: boolean;
	sidebarHidden: boolean;
	/** The server the user picked; none until they do. */
	serverId?: string;
};

const KEY = "console.workspace";

/**
 * What the window shows: the pane tree with its tabs, the new-chat card and the
 * sidebar. It lives here, not in a component, so the sidebar, the tab bar and
 * the shortcuts all read and change the same thing. Every change saves, and
 * bumps #dirty for the server push the workspace effect makes.
 */
export class Layout {
	readonly #storage: KeyValueStorage;
	readonly #state: Store<LayoutState>;
	readonly #dirty = new Store<number>(0);

	constructor(storage: KeyValueStorage) {
		this.#storage = storage;
		let saved: Partial<LayoutState> & { root?: unknown; activePaneId?: unknown; cwd?: unknown } = {};
		try {
			saved = JSON.parse(storage.getItem(KEY) ?? "{}");
		} catch {
			// An unreadable saved layout is the same as none.
		}
		const root = parseTree(saved.root) ?? emptyWorkspace();
		this.#state = new Store<LayoutState>({
			root,
			activePaneId: typeof saved.activePaneId === "string" ? saved.activePaneId : undefined,
			cwd: typeof saved.cwd === "string" ? saved.cwd : undefined,
			creating: false,
			sidebarHidden: saved.sidebarHidden === true,
			serverId: typeof saved.serverId === "string" ? saved.serverId : undefined,
		});
	}

	get state(): Readable<LayoutState> {
		return this.#state;
	}

	/** Bumps whenever the tree changes, for the effect that pushes it to the server. */
	get dirty(): Readable<number> {
		return this.#dirty;
	}

	openChat = (sessionId: string, cwd?: string) => {
		if (!sessionId) return;
		this.#apply(openTab(this.#current(), this.#targetPane(), { type: "chat", sessionId, title: "" }, cwd));
		this.#set({ creating: false, cwd: cwd ?? this.#state.get().cwd });
	};

	/** Opens one of the working surfaces, in the pane beside the chat, as the desktop splits. */
	openWorking = (kind: "files" | "changes", cwd?: string) => {
		const session = newestChat(this.#current().root)?.sessionId;
		const tab: WorkspaceTab =
			kind === "files"
				? { type: "fileTree", title: "Files" }
				: { type: "changesReview", sessionId: session, title: "Changes: Working tree" };
		this.#apply(openWorkingTab(this.#current(), tab, cwd ?? this.#state.get().cwd));
		this.#set({ creating: false });
	};

	/** Opens one file, from the tree or a link, in the pane beside the chat. */
	openFile = (path: string, cwd?: string) => {
		this.#apply(
			openWorkingTab(this.#current(), { type: "file", path, title: path.split("/").filter(Boolean).pop() ?? path }, cwd ?? this.#state.get().cwd),
		);
		this.#set({ creating: false });
	};

	selectTab = (paneId: string, id: string) => this.#apply(selectTab(this.#current(), paneId, id));

	/** Points the keyboard and new tabs at a pane, on any press inside it. */
	selectPane = (paneId: string) => {
		if (this.#state.get().activePaneId === paneId) return;
		this.#state.update((state) => ({ ...state, activePaneId: paneId }));
		this.#save();
	};

	closeTab = (paneId: string, id: string) => this.#apply(closeTab(this.#current(), paneId, id));

	splitPane = (paneId: string, direction: "horizontal" | "vertical") => this.#apply(splitPane(this.#current(), paneId, direction));

	moveTabToPane = (tab: WorkspaceTab, fromPaneId: string | undefined, toPaneId: string) =>
		this.#apply(moveTabToPane(this.#current(), tab, fromPaneId, toPaneId));

	splitForDrop = (paneId: string, zone: "left" | "right" | "top" | "bottom", tab: WorkspaceTab) =>
		this.#apply(splitForDrop(this.#current(), paneId, zone, tab));

	toggleZoom = (paneId: string) => this.#apply(toggleZoom(this.#current(), paneId));

	closePane = (paneId: string) => this.#apply(closePane(this.#current(), paneId));

	resizeSplit = (splitId: string, size0: number) => {
		this.#state.update((state) => ({ ...state, ...resizeSplit(state, splitId, size0) }));
		this.#save();
	};

	/** Names the project the working tabs act on. */
	setCwd = (cwd: string) => {
		this.#set({ cwd });
	};

	/** A chat tab follows the session's title, as the desktop renames open tabs. */
	renameChat = (sessionId: string, title: string) => {
		if (!title.trim()) return;
		const trimmed = title.split("\n").find((line) => line.trim())?.trim() ?? "";
		const walk = (node: WorkspaceNode): WorkspaceNode => {
			if (node.type === "leaf") {
				let changed = false;
				const tabs = node.tabs.map((tab) => {
					if (tab.type === "chat" && tab.sessionId === sessionId && tab.title !== trimmed) {
						changed = true;
						return { ...tab, title: trimmed };
					}
					return tab;
				});
				return changed ? { ...node, tabs } : node;
			}
			const [a, b] = [walk(node.children[0]), walk(node.children[1])];
			return a === node.children[0] && b === node.children[1] ? node : { ...node, children: [a, b] };
		};
		const root = walk(this.#state.get().root);
		if (root !== this.#state.get().root) this.#set({ root });
	};

	/** Applies a layout the server kept for this chat, when it has something to show. */
	applyPersisted = (json: unknown) => {
		const root = parseTree(json);
		if (!root || leaves(root).every((leaf) => leaf.tabs.length === 0)) return false;
		const empty = leaves(root).filter((leaf) => leaf.tabs.length === 0);
		const cleaned = empty.length ? this.#pruneEmpties(root) : root;
		this.#set({ root: cleaned, zoomedPaneId: undefined });
		return true;
	};

	#pruneEmpties(node: WorkspaceNode): WorkspaceNode {
		let state: WorkspaceOps = { root: node };
		for (const leaf of leaves(node)) if (leaf.tabs.length === 0) state = closeIfEmpty(state);
		return state.root;
	}

	/** Leaves the chat shown, for one that was deleted. */
	closeIf(sessionId: string) {
		const state = this.#state.get();
		let changed = false;
		const walk = (node: WorkspaceNode): WorkspaceNode => {
			if (node.type === "leaf") {
				const tabs = node.tabs.filter((tab) => !(tab.type === "chat" && tab.sessionId === sessionId));
				if (tabs.length !== node.tabs.length) changed = true;
				return { ...node, tabs, activeTabId: tabs.some((tab) => tabId(tab) === node.activeTabId) ? node.activeTabId : (tabs.at(-1) ? tabId(tabs.at(-1)!) : null) };
			}
			return node;
		};
		const afterTabs = walk(state.root);
		if (!changed) return;
		this.#apply({ ...state, root: afterTabs });
		// A leaf the chat left empty closes, as the desktop clears it.
		this.#apply(closeIfEmpty(this.#state.get()));
	}

	/** Moves to another server, which shows a fresh workspace until one is built. */
	selectServer = (serverId: string) => {
		this.#set({ serverId, root: emptyWorkspace(), activePaneId: undefined, zoomedPaneId: undefined, creating: false });
		this.#save();
	};

	startCreating = () => this.#set({ creating: true });

	stopCreating = () => this.#set({ creating: false });

	toggleSidebar = () => this.#setHidden(!this.#state.get().sidebarHidden);

	setSidebarHidden = (hidden: boolean) => this.#setHidden(hidden);

	#setHidden(sidebarHidden: boolean) {
		this.#set({ sidebarHidden });
	}

	#current(): WorkspaceOps {
		const { root, activePaneId, zoomedPaneId } = this.#state.get();
		return { root, activePaneId, zoomedPaneId };
	}

	/** The pane a new tab goes to: the focused one, or the first there is. */
	#targetPane(): string {
		const { root, activePaneId } = this.#state.get();
		const list = leaves(root);
		return (activePaneId && list.some(({ id }) => id === activePaneId) ? activePaneId : list[0]?.id) ?? leafNode().id;
	}

	#apply(state: WorkspaceOps) {
		this.#set({ root: state.root, activePaneId: state.activePaneId, zoomedPaneId: state.zoomedPaneId });
	}

	#set(change: Partial<LayoutState>) {
		this.#state.update((state) => ({ ...state, ...change }));
		this.#save();
	}

	#save() {
		const { root, activePaneId, cwd, sidebarHidden, serverId, creating, zoomedPaneId } = this.#state.get();
		this.#storage.setItem(KEY, JSON.stringify({ root: serializeTree(root), activePaneId, zoomedPaneId, cwd, sidebarHidden, serverId }));
		this.#dirty.update((n) => n + 1);
	}

	/** Saved shape for the server push: the desktop's PersistedWorkspace. */
	persisted(): unknown {
		const { root, activePaneId, cwd } = this.#state.get();
		return {
			id: "__default__",
			...(cwd ? { cwd } : {}),
			root: serializeTree(root),
			activePaneId: activePaneId ?? undefined,
		};
	}
}

/** The chat a workspace is saved under: its newest chat tab, if it has one. */
export const workspaceChat = (state: LayoutState): string | undefined => newestChat(state.root)?.sessionId;

export { insertTab, leafNode, leaves, tabId, type WorkspaceNode, type WorkspaceTab };
