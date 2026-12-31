/**
 * The workspace the desktop keeps: a tree of panes, each a tab strip, saved as
 * the desktop's `PersistedWorkspace` JSON so the two apps restore each other.
 * Tab ids follow the desktop's rules, since they are part of the saved shape.
 */

export type WorkspaceTab =
	| ({ type: "chat"; sessionId: string; title: string } & SharedTab)
	| ({ type: "fileTree"; title: string } & SharedTab)
	| ({ type: "changesReview"; sessionId?: string; title: string } & SharedTab)
	| ({ type: "file"; path: string; title: string } & SharedTab);

/** When a tab was last used, the desktop's rule for picking the next active tab. */
type SharedTab = { lastActiveAtMs?: number };

export type WorkspaceNode =
	| {
			type: "leaf";
			id: string;
			tabs: WorkspaceTab[];
			activeTabId: string | null;
	  }
	| {
			type: "split";
			id: string;
			direction: "horizontal" | "vertical";
			sizes: [number, number];
			children: [WorkspaceNode, WorkspaceNode];
	  };

export type LeafNode = Extract<WorkspaceNode, { type: "leaf" }>;

export const tabId = (tab: WorkspaceTab): string => {
	switch (tab.type) {
		case "chat":
			return `chat:${tab.sessionId}`;
		case "fileTree":
			return "files";
		case "changesReview":
			return "changes";
		case "file":
			return `file:${tab.path}`;
	}
};

/** The title a tab shows: the first non-blank line, as the desktop trims it. */
export const tabTitle = (tab: WorkspaceTab): string =>
	(tab.type === "file" ? tab.title : tab.title).split("\n").find((line) => line.trim())?.trim() ?? "";

let counter = 0;

/** An id no other pane or split has held in this session, like the desktop's nanos ids. */
const freshId = (prefix: string) => `${prefix}-${Date.now().toString(16)}-${counter++}`;

export const leafNode = (tabs: WorkspaceTab[] = []): LeafNode => ({
	type: "leaf",
	id: freshId("pane"),
	tabs,
	activeTabId: null,
});

export const emptyWorkspace = (): LeafNode => leafNode();

export const leaves = (node: WorkspaceNode): LeafNode[] =>
	node.type === "leaf" ? [node] : [...leaves(node.children[0]), ...leaves(node.children[1])];

export const findLeaf = (node: WorkspaceNode, paneId: string): LeafNode | undefined =>
	leaves(node).find(({ id }) => id === paneId);

const replaceLeaf = (node: WorkspaceNode, paneId: string, with_: WorkspaceNode): WorkspaceNode => {
	if (node.type === "leaf") return node.id === paneId ? with_ : node;
	const left = replaceLeaf(node.children[0], paneId, with_);
	const right = left === node.children[0] ? replaceLeaf(node.children[1], paneId, with_) : node.children[1];
	return { ...node, children: [left, right] };
};

/** The pane that holds the newest chat tab, or the first chat-holding pane. */
export const chatPane = (node: WorkspaceNode): LeafNode | undefined => {
	const chatTabs = (leaf: LeafNode) => leaf.tabs.filter((tab) => tab.type === "chat");
	const holders = leaves(node).filter((leaf) => chatTabs(leaf).length > 0);
	if (holders.length === 0) return undefined;
	const newest = (leaf: LeafNode) =>
		Math.max(0, ...chatTabs(leaf).map((tab) => tab.lastActiveAtMs ?? 0));
	return holders.sort((a, b) => newest(b) - newest(a))[0];
};

const stamp = (tab: WorkspaceTab): WorkspaceTab =>
	tab.type === "chat" ? { ...tab, lastActiveAtMs: Date.now() } : tab;

export type WorkspaceOps = {
	/** The tree, the focused pane and any zoom, as one immutable state. */
	root: WorkspaceNode;
	activePaneId?: string;
	zoomedPaneId?: string;
	cwd?: string;
};

/** Puts a tab in a pane and selects it; a chat already open anywhere is only focused. */
export function openTab(state: WorkspaceOps, paneId: string, tab: WorkspaceTab, cwd?: string): WorkspaceOps {
	const id = tabId(tab);
	if (tab.type === "chat") {
		for (const leaf of leaves(state.root)) {
			if (leaf.tabs.some((existing) => existing.type === "chat" && existing.sessionId === tab.sessionId)) {
				return selectTab({ ...state, zoomedPaneId: undefined }, leaf.id, id);
			}
		}
	}
	return insertTab(state, paneId, tab, cwd);
}

/** Inserts without the chat dedupe, for a tab that belongs in a chosen pane. */
export function insertTab(state: WorkspaceOps, paneId: string, tab: WorkspaceTab, cwd?: string): WorkspaceOps {
	const id = tabId(tab);
	// A tab lives in one pane: anywhere else it stood, it is gone first.
	const from = leaves(state.root).find((leaf) => leaf.id !== paneId && leaf.tabs.some((existing) => tabId(existing) === id));
	const cleared = from ? closeTab({ ...state, zoomedPaneId: undefined }, from.id, id) : state;
	const leaf = findLeaf(cleared.root, paneId) ?? leaves(cleared.root)[0];
	const tabs = leaf.tabs.some((existing) => tabId(existing) === id)
		? leaf.tabs.map((existing) => (tabId(existing) === id ? stamp(tab) : existing))
		: [...leaf.tabs, stamp(tab)];
	const root = replaceLeaf(cleared.root, leaf.id, { ...leaf, tabs, activeTabId: id });
	return { ...cleared, root, activePaneId: leaf.id, zoomedPaneId: undefined, cwd: cwd ?? state.cwd };
}

/** The desktop's rule for Files, Changes and friends: never inside the chat pane. */
export function openWorkingTab(
	state: WorkspaceOps,
	tab: WorkspaceTab,
	cwd?: string,
	makePane: () => WorkspaceNode = () => leafNode(),
): WorkspaceOps {
	const withoutZoom = { ...state, zoomedPaneId: undefined };
	const chat = chatPane(withoutZoom.root);
	if (chat) {
		const other = leaves(withoutZoom.root).find(({ id }) => id !== chat.id);
		if (other) return insertTab(withoutZoom, other.id, tab, cwd);
		const pane = makePane();
		const split: WorkspaceNode = {
			type: "split",
			id: freshId("split"),
			direction: "horizontal",
			sizes: [50, 50],
			children: [chat, pane],
		};
		return insertTab({ ...withoutZoom, root: split }, pane.id, tab, cwd);
	}
	const active = state.activePaneId ? findLeaf(withoutZoom.root, state.activePaneId) : undefined;
	return insertTab(withoutZoom, (active ?? leaves(withoutZoom.root)[0]).id, tab, cwd);
}

export function selectTab(state: WorkspaceOps, paneId: string, tabId_: string): WorkspaceOps {
	const leaf = findLeaf(state.root, paneId);
	if (!leaf) return state;
	const tabs = leaf.tabs.map((tab) => (tabId(tab) === tabId_ ? stamp(tab) : tab));
	const root = replaceLeaf(state.root, paneId, { ...leaf, tabs, activeTabId: tabId_ });
	return { ...state, root, activePaneId: paneId };
}

/** Closes a tab; the remaining tab the user used last becomes active, as the desktop picks. */
export function closeTab(state: WorkspaceOps, paneId: string, tabId_: string): WorkspaceOps {
	const leaf = findLeaf(state.root, paneId);
	if (!leaf) return state;
	const closed = leaf.tabs.find((tab) => tabId(tab) === tabId_);
	const tabs = leaf.tabs.filter((tab) => tabId(tab) !== tabId_);
	if (tabs.length === 0) {
		// The desktop keeps the split and leaves an empty pane in place, so
		// closing the last tab of Files or an editor never snaps the chat wide.
		return {
			...state,
			root: replaceLeaf(state.root, paneId, { ...leaf, tabs, activeTabId: null }),
			activePaneId: state.activePaneId === paneId ? leaves(state.root).find((other) => other.id !== paneId)?.id : state.activePaneId,
		};
	}
	const wasActive = leaf.activeTabId === tabId_;
	if (!wasActive) return { ...state, root: replaceLeaf(state.root, paneId, { ...leaf, tabs }) };
	const remaining = [...tabs].sort((a, b) => (b.lastActiveAtMs ?? 0) - (a.lastActiveAtMs ?? 0))[0] ?? tabs[Math.max(leaf.tabs.indexOf(closed!) - 1, 0)];
	const activeTabId = tabId(remaining);
	return {
		...state,
		root: replaceLeaf(state.root, paneId, {
			...leaf,
			tabs: tabs.map((tab) => (tabId(tab) === activeTabId ? stamp(tab) : tab)),
			activeTabId,
		}),
	};
}

/** Splits a pane in two, both sides half, the pane's tabs staying with the first child. */
export function splitPane(state: WorkspaceOps, paneId: string, direction: "horizontal" | "vertical", carryTab?: WorkspaceTab): WorkspaceOps {
	const leaf = findLeaf(state.root, paneId);
	if (!leaf) return state;
	const rest = carryTab ? leaf.tabs.filter((tab) => tabId(tab) !== tabId(carryTab)) : leaf.tabs;
	const carried = carryTab ? [carryTab] : [];
	const first: WorkspaceNode = { ...leaf, tabs: rest, activeTabId: rest.length ? leaf.activeTabId : null };
	const second = leafNode(carried);
	second.activeTabId = carried.length ? tabId(carried[0]) : null;
	const split: WorkspaceNode = { type: "split", id: freshId("split"), direction, sizes: [50, 50], children: [first, second] };
	const root = replaceLeaf(state.root, paneId, split);
	return { ...state, root, activePaneId: second.id, zoomedPaneId: undefined };
}

/** Swaps the target pane for the two sides the drop names, carrying the dragged tab. */
export function splitForDrop(
	state: WorkspaceOps,
	paneId: string,
	zone: "left" | "right" | "top" | "bottom",
	tab: WorkspaceTab,
): WorkspaceOps {
	const leaf = findLeaf(state.root, paneId);
	if (!leaf) return state;
	const direction = zone === "left" || zone === "right" ? "horizontal" : "vertical";
	const withoutTab: WorkspaceNode = {
		...leaf,
		tabs: leaf.tabs.filter((existing) => tabId(existing) !== tabId(tab)),
		activeTabId: leaf.activeTabId === tabId(tab) ? null : leaf.activeTabId,
	};
	if (withoutTab.tabs.length === 0 && leaves(state.root).length > 1) {
		// The pane empties out, so the split takes its place whole.
		const fresh = leafNode([tab]);
		fresh.activeTabId = tabId(tab);
		const split: WorkspaceNode = {
			type: "split",
			id: freshId("split"),
			direction,
			sizes: [50, 50],
			children: zone === "left" || zone === "top" ? [fresh, { ...leaf, tabs: [], activeTabId: null }] : [{ ...leaf, tabs: [], activeTabId: null }, fresh],
		};
		// An empty sibling closes right away, like the desktop's close-after-move.
		return closeIfEmpty({ ...state, root: replaceLeaf(state.root, paneId, split) });
	}
	const fresh = leafNode([tab]);
	fresh.activeTabId = tabId(tab);
	const split: WorkspaceNode = {
		type: "split",
		id: freshId("split"),
		direction,
		sizes: [50, 50],
		children: zone === "left" || zone === "top" ? [fresh, leaf] : [leaf, fresh],
	};
	return { ...state, root: replaceLeaf(state.root, paneId, split), activePaneId: fresh.id, zoomedPaneId: undefined };
}

/** Adds a dragged tab to a pane, removing it from where it came from. */
export function moveTabToPane(state: WorkspaceOps, tab: WorkspaceTab, fromPaneId: string | undefined, toPaneId: string): WorkspaceOps {
	const cleared = fromPaneId && fromPaneId !== toPaneId ? closeTab({ ...state, zoomedPaneId: undefined }, fromPaneId, tabId(tab)) : state;
	return insertTab(cleared, toPaneId, tab);
}

/** Removes an empty leaf; the last leaf always stays. */
export function closeIfEmpty(state: WorkspaceOps): WorkspaceOps {
	const list = leaves(state.root);
	const empty = list.find((leaf) => leaf.tabs.length === 0);
	if (!empty || list.length < 2) return state;
	const root = prune(state.root, empty.id);
	const rest = leaves(root);
	return { ...state, root, activePaneId: rest.some(({ id }) => id === state.activePaneId) ? state.activePaneId : rest[0]?.id };
}

const prune = (node: WorkspaceNode, paneId: string): WorkspaceNode => {
	if (node.type !== "split") return node;
	const [a, b] = node.children;
	if (a.type === "leaf" && a.id === paneId) return b;
	if (b.type === "leaf" && b.id === paneId) return a;
	return { ...node, children: [prune(a, paneId), prune(b, paneId)] as [WorkspaceNode, WorkspaceNode] };
};

export function closePane(state: WorkspaceOps, paneId: string): WorkspaceOps {
	if (leaves(state.root).length < 2) return state;
	const root = prune(state.root, paneId);
	const rest = leaves(root);
	return { ...state, root, activePaneId: rest[0]?.id, zoomedPaneId: undefined };
}

export function toggleZoom(state: WorkspaceOps, paneId: string): WorkspaceOps {
	const zooming = state.zoomedPaneId !== paneId && leaves(state.root).length > 1;
	return { ...state, zoomedPaneId: zooming ? paneId : undefined, activePaneId: paneId };
}

/** Resizes one split during a drag; sizes stay percentages clamped to 10..90. */
export function resizeSplit(state: WorkspaceOps, splitId: string, size0: number): WorkspaceOps {
	const clamp = (value: number) => Math.min(90, Math.max(10, Math.round(value)));
	const walk = (node: WorkspaceNode): WorkspaceNode => {
		if (node.type !== "split") return node;
		if (node.id === splitId) {
			const first = clamp(size0);
			return { ...node, sizes: [first, 100 - first] };
		}
		return { ...node, children: [walk(node.children[0]), walk(node.children[1])] as [WorkspaceNode, WorkspaceNode] };
	};
	return { ...state, root: walk(state.root) };
}

/** The most recently used chat tab anywhere, the one a layout is saved under. */
export const newestChat = (node: WorkspaceNode): (WorkspaceTab & { type: "chat" }) | undefined => {
	const chats = leaves(node).flatMap((leaf) => leaf.tabs.filter((tab): tab is WorkspaceTab & { type: "chat" } => tab.type === "chat"));
	return chats.sort((a, b) => (b.lastActiveAtMs ?? 0) - (a.lastActiveAtMs ?? 0))[0];
};

// --- The saved shape, the desktop's PersistedWorkspace. ---

/** What a leaf or split serializes to; ids are keys only, so plain ones are fine. */
export type PersistedTab = Record<string, unknown> & { type: string };

export function serializeTree(node: WorkspaceNode, projectId?: string): unknown {
	if (node.type === "split") {
		return {
			type: "split",
			id: node.id,
			direction: node.direction,
			sizes: node.sizes,
			children: [serializeTree(node.children[0], projectId), serializeTree(node.children[1], projectId)],
		};
	}
	return {
		type: "leaf",
		id: node.id,
		tabs: node.tabs.map((tab) => serializeTab(tab, projectId)),
		activeTabId: node.activeTabId,
	};
}

function serializeTab(tab: WorkspaceTab, projectId?: string): PersistedTab {
	const base: PersistedTab = {
		type: tab.type,
		title: tabTitle(tab),
		...(projectId ? { project_id: projectId } : {}),
	};
	if (tab.type === "chat") return { ...base, sessionId: tab.sessionId, ...(tab.lastActiveAtMs ? { lastActiveAtMs: tab.lastActiveAtMs } : {}) };
	if (tab.type === "changesReview") return { ...base, ...(tab.sessionId ? { sessionId: tab.sessionId } : {}) };
	if (tab.type === "file") return { ...base, path: tab.path, title: tab.title };
	return base;
}

/** Reads the desktop's JSON, dropping tab kinds the web cannot show. */
export function parseTree(json: unknown): WorkspaceNode | undefined {
	const node = parseNode(json);
	if (!node) return undefined;
	// A tab lives in one pane: a saved tree that says twice is read once.
	const seen = new Set<string>();
	const walk = (part: WorkspaceNode): WorkspaceNode | undefined => {
		if (part.type === "leaf") {
			const tabs = part.tabs.filter((tab) => {
				const id = tabId(tab);
				if (seen.has(id)) return false;
				seen.add(id);
				return true;
			});
			if (tabs.length === 0) return undefined;
			return { ...part, tabs, activeTabId: tabs.some((tab) => tabId(tab) === part.activeTabId) ? part.activeTabId : tabId(tabs.at(-1)!) };
		}
		const left = walk(part.children[0]);
		const right = walk(part.children[1]);
		// An emptied pane goes, as the desktop clears it, when a sibling remains.
		if (!left) return right;
		if (!right) return left;
		return { ...part, children: [left, right] as [WorkspaceNode, WorkspaceNode] };
	};
	return walk(node);
}

function parseNode(json: unknown): WorkspaceNode | undefined {
	if (!json || typeof json !== "object") return undefined;
	const value = json as Record<string, unknown>;
	if (value.type === "split") {
		const children = Array.isArray(value.children) ? value.children : [];
		const [a, b] = children;
		const left = parseNode(a);
		const right = parseNode(b);
		if (!left || !right) return undefined;
		const sizes = Array.isArray(value.sizes) && value.sizes.length === 2 ? value.sizes : [50, 50];
		return {
			type: "split",
			id: typeof value.id === "string" ? value.id : freshId("split"),
			direction: value.direction === "vertical" ? "vertical" : "horizontal",
			sizes: [Number(sizes[0]) || 50, Number(sizes[1]) || 50],
			children: [left, right],
		};
	}
	if (value.type !== "leaf" || !Array.isArray(value.tabs)) return undefined;
	const tabs = value.tabs.map(parseTab).filter((tab): tab is WorkspaceTab => tab !== undefined);
	const id = typeof value.id === "string" ? value.id : freshId("pane");
	return { type: "leaf", id, tabs, activeTabId: typeof value.activeTabId === "string" ? value.activeTabId : null };
}

function parseTab(json: unknown): WorkspaceTab | undefined {
	if (!json || typeof json !== "object") return undefined;
	const value = json as Record<string, unknown>;
	const title = typeof value.title === "string" ? value.title : "";
	const lastActiveAtMs = typeof value.lastActiveAtMs === "number" ? value.lastActiveAtMs : undefined;
	switch (value.type) {
		case "chat":
			return typeof value.sessionId === "string" ? { type: "chat", sessionId: value.sessionId, title, lastActiveAtMs } : undefined;
		case "fileTree":
			return { type: "fileTree", title: title || "Files" };
		case "changesReview":
			return { type: "changesReview", sessionId: typeof value.sessionId === "string" ? value.sessionId : undefined, title: title || "Changes" };
		case "file":
			return typeof value.path === "string" ? { type: "file", path: value.path, title: title || value.path.split("/").pop() || value.path } : undefined;
		// Terminal, browser, PR and the rest have no web surface yet; they restore as gone.
		default:
			return undefined;
	}
}
