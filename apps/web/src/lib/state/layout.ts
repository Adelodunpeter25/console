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
	/** The checkout the active desk's working tabs act on. */
	cwd?: string;
	/** The new-chat card is up. */
	creating: boolean;
	sidebarHidden: boolean;
	/** The server the user picked; none until they do. */
	serverId?: string;
	/** The desktop's workspace key for the active desk. */
	deskKey?: string;
};

/** One desk: a pane tree and its checkout, saved under a workspace key. */
type Desk = WorkspaceOps & { cwd?: string };

type SavedShape = {
	desks?: Record<string, { root: unknown; activePaneId?: unknown; zoomedPaneId?: unknown; cwd?: unknown }>;
	activeDeskKey?: unknown;
	serverId?: unknown;
	sidebarHidden?: unknown;
	/** The old single-desk shape, migrated into one desk on first load. */
	root?: unknown;
	activePaneId?: unknown;
	zoomedPaneId?: unknown;
	cwd?: unknown;
};

const KEY = "console.workspace";
const SESSION_SEP = "::session::";
const SERVER_SEP = "::srv::";

/** The desktop's key shape: server, project and one chat (or worktree) per desk. */
export const sessionWorkspaceKey = (serverId: string | undefined, projectId: string | undefined, sessionId: string) =>
	`${serverId ?? "none"}${SERVER_SEP}${projectId ?? "none"}${SESSION_SEP}${sessionId}`;

export const sessionOfWorkspaceKey = (key?: string): string | undefined => key?.split(SESSION_SEP)[1];

export const projectOfWorkspaceKey = (key?: string): string | undefined =>
	key?.split(SESSION_SEP)[0]?.split(SERVER_SEP)[1];

/**
 * One desk per chat, as on the desktop: choosing a chat parks the outgoing desk
 * whole and restores the target desk with its own split, tabs and checkout.
 * Every change saves to IndexedDB, and content changes mark the desk dirty for
 * the per-session layout push.
 */
export class Layout {
	readonly #storage: KeyValueStorage;
	readonly #state: Store<LayoutState>;
	readonly #dirty = new Store<number>(0);
	/** The desk the next server push should save; may be a parked desk. */
	readonly #dirtyKey = new Store<string | undefined>(undefined);

	#desks = new Map<string, Desk>();
	#activeKey?: string;
	#creating = false;
	#sidebarHidden = false;
	#serverId?: string;

	constructor(storage: KeyValueStorage) {
		this.#storage = storage;
		let saved: SavedShape = {};
		try {
			saved = JSON.parse(storage.getItem(KEY) ?? "{}");
		} catch {
			// An unreadable saved layout is the same as none.
		}

		if (saved.desks && typeof saved.desks === "object") {
			for (const [key, value] of Object.entries(saved.desks)) {
				if (key.startsWith("none::")) continue; // a desk migrated before the server was known
				const root = parseTree(value.root);
				if (!root) continue;
				this.#desks.set(key, {
					root,
					activePaneId: typeof value.activePaneId === "string" ? value.activePaneId : undefined,
					zoomedPaneId: typeof value.zoomedPaneId === "string" ? value.zoomedPaneId : undefined,
					cwd: typeof value.cwd === "string" ? value.cwd : undefined,
				});
			}
			if (typeof saved.activeDeskKey === "string" && this.#desks.has(saved.activeDeskKey)) {
				this.#activeKey = saved.activeDeskKey;
			}
		}
		this.#sidebarHidden = saved.sidebarHidden === true;
		this.#serverId = typeof saved.serverId === "string" ? saved.serverId : undefined;

		if (!saved.desks && saved.root) {
			// Migrate the web's former single global desk to its chat's desk.
			const root = parseTree(saved.root);
			if (root) {
				const chat = newestChat(root)?.sessionId;
				const key = chat ? sessionWorkspaceKey(this.#serverId, undefined, chat) : undefined;
				const desk: Desk = {
					root,
					activePaneId: typeof saved.activePaneId === "string" ? saved.activePaneId : undefined,
					zoomedPaneId: typeof saved.zoomedPaneId === "string" ? saved.zoomedPaneId : undefined,
					cwd: typeof saved.cwd === "string" ? saved.cwd : undefined,
				};
				if (key) {
					this.#desks.set(key, desk);
					this.#activeKey = key;
				} else {
					this.#desks.set("::desk::main", desk);
					this.#activeKey = "::desk::main";
				}
			}
		}

		this.#state = new Store<LayoutState>(this.#view());
	}

	get state(): Readable<LayoutState> {
		return this.#state;
	}

	/** Bumps whenever a desk's content changes, for the per-session layout push. */
	get dirty(): Readable<number> {
		return this.#dirty;
	}

	/** The workspace key of the desk that most recently changed. */
	get dirtyKey(): Readable<string | undefined> {
		return this.#dirtyKey;
	}

	openChat = (sessionId: string, cwd?: string, projectId?: string) => {
		if (!sessionId) return;
		const key = sessionWorkspaceKey(this.#serverId, projectId, sessionId);
		// The URL can open a chat before its session metadata arrives, creating
		// a desk under "none"; adopt that desk under the qualified key instead
		// of starting a second one.
		for (const existingKey of [...this.#desks.keys()]) {
			if (existingKey === key || sessionOfWorkspaceKey(existingKey) !== sessionId) continue;
			const existing = this.#desks.get(existingKey)!;
			this.#desks.delete(existingKey);
			if (!this.#desks.has(key)) this.#desks.set(key, existing);
			if (this.#activeKey === existingKey) this.#activeKey = key;
		}
		if (key !== this.#activeKey) {
			// Park the outgoing desk whole; opening this chat later brings it back.
			this.#activeKey = key;
			if (!this.#desks.has(key)) {
				const first = leafNode([{ type: "chat", sessionId, title: "" }]);
				first.activeTabId = `chat:${sessionId}`;
				this.#desks.set(key, { root: first, activePaneId: first.id, cwd });
			}
		} else {
			const desk = this.#desk();
			this.#desks.set(key, { ...desk, ...openTab(desk, this.#targetPane(), { type: "chat", sessionId, title: "" }, cwd) });
		}
		// A chat lives in exactly one workspace, even across projects.
		for (const [otherKey, desk] of this.#desks) {
			if (otherKey === key) continue;
			const cleaned = removeChatTab(desk.root, sessionId);
			if (cleaned !== desk.root) this.#desks.set(otherKey, { ...desk, root: cleaned });
		}
		this.#creating = false;
		this.#refresh(false);
	};

	/** Opens one of the working surfaces, in the pane beside the chat, as the desktop splits. */
	openWorking = (kind: "files" | "changes", cwd?: string) => {
		const session = sessionOfWorkspaceKey(this.#activeKey) ?? newestChat(this.#current().root)?.sessionId;
		const tab: WorkspaceTab =
			kind === "files"
				? { type: "fileTree", title: "Files" }
				: { type: "changesReview", sessionId: session, title: "Changes: Working tree" };
		this.#update((desk) => openWorkingTab(desk, tab, cwd ?? desk.cwd));
		this.#creating = false;
	};

	/** Opens one file, from the tree or a link, in the pane beside the chat. */
	openFile = (path: string, cwd?: string) => {
		this.#update((desk) =>
			openWorkingTab(desk, { type: "file", path, title: path.split("/").filter(Boolean).pop() ?? path }, cwd ?? desk.cwd),
		);
		this.#creating = false;
	};

	selectTab = (paneId: string, id: string) => this.#update((desk) => selectTab(desk, paneId, id));

	/** Points the keyboard and new tabs at a pane, on any press inside it. */
	selectPane = (paneId: string) => {
		const desk = this.#desk();
		if (desk.activePaneId === paneId) return;
		this.#desks.set(this.#activeKey!, { ...desk, activePaneId: paneId });
		this.#refresh(false);
	};

	closeTab = (paneId: string, id: string) => {
		const desk = this.#desk();
		const after = closeTab(desk, paneId, id);
		// Closing a chat tab parks its desk whole, as the desktop does, so its
		// files and editors come back when that chat is opened again.
		const park = id.startsWith("chat:") && leaves(after.root).some((leaf) => leaf.tabs.length > 0);
		if (park) {
			const key = this.#activeKey;
			this.#dirtyKey.set(key);
			this.#dirty.update((n) => n + 1);
			this.#activeKey = undefined;
			this.#refresh(false);
			return;
		}
		this.#update(() => after);
	};

	splitPane = (paneId: string, direction: "horizontal" | "vertical") =>
		this.#update((desk) => splitPane(desk, paneId, direction));

	moveTabToPane = (tab: WorkspaceTab, fromPaneId: string | undefined, toPaneId: string) =>
		this.#update((desk) => moveTabToPane(desk, tab, fromPaneId, toPaneId));

	splitForDrop = (paneId: string, zone: "left" | "right" | "top" | "bottom", tab: WorkspaceTab) =>
		this.#update((desk) => splitForDrop(desk, paneId, zone, tab));

	toggleZoom = (paneId: string) => this.#update((desk) => toggleZoom(desk, paneId));

	closePane = (paneId: string) => this.#update((desk) => closePane(desk, paneId));

	resizeSplit = (splitId: string, size0: number) => this.#update((desk) => resizeSplit(desk, splitId, size0));

	/** Names the checkout the active desk's working tabs act on. */
	setCwd = (cwd: string) => {
		this.#update((desk) => ({ ...desk, cwd }));
	};

	/** A chat tab follows the session's title, as the desktop renames open tabs. */
	renameChat = (sessionId: string, title: string) => {
		if (!title.trim()) return;
		const trimmed = title.split("\n").find((line) => line.trim())?.trim() ?? "";
		let changed = false;
		for (const [key, desk] of this.#desks) {
			const root = renameChatInTree(desk.root, sessionId, trimmed);
			if (root !== desk.root) {
				this.#desks.set(key, { ...desk, root });
				changed = true;
			}
		}
		if (changed) this.#refresh(true);
	};

	/** Applies a layout the server kept for this chat to its own desk. */
	applyPersisted = (json: unknown, sessionId?: string) => {
		const root = parseTree(json);
		if (!root || leaves(root).every((leaf) => leaf.tabs.length === 0)) return false;
		const empty = leaves(root).filter((leaf) => leaf.tabs.length === 0);
		const cleaned = empty.length ? pruneEmpties(root) : root;
		const key = sessionId
			? [...this.#desks.keys()].find((k) => sessionOfWorkspaceKey(k) === sessionId) ?? sessionWorkspaceKey(this.#serverId, undefined, sessionId)
			: this.#activeKey;
		if (!key) return false;
		const desk = this.#desks.get(key);
		this.#desks.set(key, { ...(desk ?? emptyWorkspace()), root: cleaned, zoomedPaneId: undefined });
		this.#refresh(false);
		return true;
	};

	/** Deletes the desk of a chat that was settled or deleted. */
	closeIf = (sessionId: string) => {
		let changed = false;
		for (const [key, desk] of this.#desks) {
			if (sessionOfWorkspaceKey(key) === sessionId) {
				this.#desks.delete(key);
				if (this.#activeKey === key) this.#activeKey = undefined;
				changed = true;
			} else {
				const root = removeChatTab(desk.root, sessionId);
				if (root !== desk.root) {
					this.#desks.set(key, { ...desk, root });
					changed = true;
				}
			}
		}
		if (changed) this.#refresh(false);
	};

	/** Moves to another server, parking this server's desks under their keys. */
	selectServer = (serverId: string) => {
		if (serverId !== this.#serverId) {
			this.#serverId = serverId;
			this.#activeKey = undefined;
		}
		this.#creating = false;
		this.#refresh(false);
	};

	startCreating = () => {
		this.#creating = true;
		this.#refresh(false);
	};

	stopCreating = () => {
		this.#creating = false;
		this.#refresh(false);
	};

	toggleSidebar = () => this.#setHidden(!this.#sidebarHidden);

	setSidebarHidden = (hidden: boolean) => this.#setHidden(hidden);

	#setHidden(sidebarHidden: boolean) {
		this.#sidebarHidden = sidebarHidden;
		this.#refresh(false);
	}

	/** Saved shape for the server push: the desktop's PersistedWorkspace for one desk. */
	persistedFor = (key?: string): unknown => {
		const target = key ?? this.#activeKey;
		const desk = target ? this.#desks.get(target) : undefined;
		const root = desk?.root ?? emptyWorkspace();
		return {
			id: target ?? "__default__",
			...(desk?.cwd ? { cwd: desk.cwd } : {}),
			root: serializeTree(root, target ? projectOfWorkspaceKey(target) : undefined),
			activePaneId: desk?.activePaneId ?? undefined,
		};
	};

	#view(): LayoutState {
		const desk = this.#desks.get(this.#activeKey!) ?? this.#emptyDesk();
		return {
			...desk,
			creating: this.#creating,
			sidebarHidden: this.#sidebarHidden,
			serverId: this.#serverId,
			deskKey: this.#activeKey,
		};
	}

	#emptyDesk(): Desk {
		return { root: emptyWorkspace() };
	}

	#desk(): Desk {
		return this.#desks.get(this.#activeKey!) ?? this.#emptyDesk();
	}

	#current(): WorkspaceOps {
		const { root, activePaneId, zoomedPaneId } = this.#desk();
		return { root, activePaneId, zoomedPaneId };
	}

	#targetPane(): string {
		const { root, activePaneId } = this.#desk();
		const list = leaves(root);
		return (activePaneId && list.some(({ id }) => id === activePaneId) ? activePaneId : list[0]?.id) ?? leafNode().id;
	}

	#update(change: (desk: Desk) => WorkspaceOps) {
		const key = this.#activeKey;
		if (!key) return;
		const desk = this.#desk();
		const next = change(desk);
		this.#desks.set(key, { ...next, cwd: desk.cwd });
		this.#dirtyKey.set(key);
		this.#refresh(true);
	}

	#refresh(dirty: boolean) {
		this.#state.set(this.#view());
		this.#save();
		if (dirty) this.#dirty.update((n) => n + 1);
	}

	#save() {
		const desks: SavedShape["desks"] = {};
		for (const [key, desk] of this.#desks) {
			desks[key] = {
				root: serializeTree(desk.root, projectOfWorkspaceKey(key)),
				activePaneId: desk.activePaneId,
				zoomedPaneId: desk.zoomedPaneId,
				cwd: desk.cwd,
			};
		}
		this.#storage.setItem(
			KEY,
			JSON.stringify({ desks, activeDeskKey: this.#activeKey, serverId: this.#serverId, sidebarHidden: this.#sidebarHidden }),
		);
	}
}

/** The chat a desk is saved under: its newest chat tab, if it has one. */
export const workspaceChat = (state: LayoutState): string | undefined => newestChat(state.root)?.sessionId;

function renameChatInTree(node: WorkspaceNode, sessionId: string, title: string): WorkspaceNode {
	if (node.type === "leaf") {
		let changed = false;
		const tabs = node.tabs.map((tab) => {
			if (tab.type === "chat" && tab.sessionId === sessionId && tab.title !== title) {
				changed = true;
				return { ...tab, title };
			}
			return tab;
		});
		return changed ? { ...node, tabs } : node;
	}
	const [a, b] = [renameChatInTree(node.children[0], sessionId, title), renameChatInTree(node.children[1], sessionId, title)];
	return a === node.children[0] && b === node.children[1] ? node : { ...node, children: [a, b] as [WorkspaceNode, WorkspaceNode] };
}

function removeChatTab(node: WorkspaceNode, sessionId: string): WorkspaceNode {
	if (node.type === "leaf") {
		const id = `chat:${sessionId}`;
		if (!node.tabs.some((tab) => tabId(tab) === id)) return node;
		const tabs = node.tabs.filter((tab) => tabId(tab) !== id);
		return { ...node, tabs, activeTabId: tabs.some((tab) => tabId(tab) === node.activeTabId) ? node.activeTabId : (tabs.at(-1) ? tabId(tabs.at(-1)!) : null) };
	}
	const [a, b] = [removeChatTab(node.children[0], sessionId), removeChatTab(node.children[1], sessionId)];
	return a === node.children[0] && b === node.children[1] ? node : { ...node, children: [a, b] as [WorkspaceNode, WorkspaceNode] };
}

function pruneEmpties(node: WorkspaceNode): WorkspaceNode {
	let state: WorkspaceOps = { root: node };
	for (const leaf of leaves(node)) if (leaf.tabs.length === 0) state = closeIfEmpty(state);
	return state.root;
}

export { insertTab, leafNode, leaves, tabId, type WorkspaceNode, type WorkspaceTab };
