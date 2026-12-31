<script lang="ts">
	import { app } from "../app.ts";
	import { windowShortcuts } from "./utils/shortcuts.ts";
	import { createToggles } from "./utils/toggles.svelte.ts";
	import { useReadable } from "./utils/use-readable.svelte.ts";
	import Icon from "./components/Icon.svelte";
	import IconButton from "./components/IconButton.svelte";
	import NewChatCard from "./components/NewChatCard.svelte";
	import Sidebar from "./sidebar/Sidebar.svelte";
	import PaneTree from "./workspace/PaneTree.svelte";
	import { findLeaf, leaves, tabId } from "$lib/state/workspace.ts";
	import { sessionOfWorkspaceKey } from "$lib/state/layout.ts";
	import { composerFocus } from "./utils/focus-composer.svelte.ts";

	let { name, email }: { name: string; email: string } = $props();

	const servers = app.servers;
	const toggles = createToggles(app.storage, "console.sidebar");

	const layout = app.layout;
	const shown = useReadable(() => layout.state);
	const dirty = useReadable(() => layout.dirty);
	const chosen = $derived(shown.current?.serverId);
	const root = $derived(shown.current?.root);
	const activePaneId = $derived(shown.current?.activePaneId);
	const zoomedPaneId = $derived(shown.current?.zoomedPaneId);
	const creating = $derived(shown.current?.creating ?? false);
	const hidden = $derived(shown.current?.sidebarHidden ?? false);

	// The first server that can be reached from a browser, until the user picks one.
	const serverId = $derived(
		chosen && $servers.some(({ id }) => id === chosen)
			? chosen
			: ($servers.find(({ url }) => url)?.id ?? $servers[0]?.id),
	);
	// A server gets a new handle when its address changes, so ask again with the list.
	const handle = $derived($servers && serverId ? app.server(serverId) : undefined);
	const model = useReadable(() => handle?.sessions);

	// Keeps the saved server, and with it the saved workspace, only while that server is still the one shown.
	$effect(() => {
		if (serverId && serverId !== chosen) layout.selectServer(serverId);
	});

	const activeChatId = $derived.by(() => {
		const pane = activePaneId ? (root ? findLeaf(root, activePaneId) : undefined) : undefined;
		const tab = pane?.tabs.find((tab) => tab.type === "chat" && `${tab.type}:${tab.sessionId}` === pane.activeTabId);
		return tab?.type === "chat" ? tab.sessionId : undefined;
	});

	// The chat a workspace is saved under: its newest chat tab, if it has one.
	const workspaceSession = $derived.by(() => {
		if (!root) return undefined;
		let best: { at: number; id: string } | undefined;
		for (const leaf of leaves(root)) {
			for (const tab of leaf.tabs) {
				if (tab.type !== "chat") continue;
				const at = tab.lastActiveAtMs ?? 0;
				if (!best || at > best.at) best = { at, id: tab.sessionId };
			}
		}
		return best?.id;
	});

	const chatCwd = $derived(
		model.current && handle && activeChatId
			? handle.sessions.items.find((item) => item.id === activeChatId)?.cwd
			: undefined,
	);

	const chatTitle = (sessionId: string) => handle?.sessions.items.find((item) => item.id === sessionId)?.title;
	void chatTitle;

	// Open tabs carry the session's title, as the desktop renames them.
	$effect(() => {
		void dirty.current;
		if (!handle) return;
		for (const session of handle.sessions.items) {
			if (session.title) layout.renameChat(session.id, session.title);
		}
	});

	// --- The workspace follows the server, and the server follows the workspace. ---

	const restored = new Set<string>();
	const versions = new Map<string, number>();

	/** Switching chats switches desks; the session supplies its project and checkout. */
	function openChat(sessionId: string) {
		if (!sessionId) return;
		const session = handle?.sessions.items.find((item) => item.id === sessionId);
		layout.openChat(sessionId, session?.cwd, session?.projectId);
	}

	// A chat opened from the URL or the sidebar first asks what the server kept of its desk.
	$effect(() => {
		const session = sessionOfWorkspaceKey(shown.current?.deskKey) ?? workspaceSession;
		if (!session || !handle || restored.has(session)) return;
		restored.add(session);
		void handle.client.layouts
			.get(session)
			.then((saved) => {
				if (saved && sessionOfWorkspaceKey(layout.state.get().deskKey) === session) {
					versions.set(session, saved.version);
					try {
						const parsed = JSON.parse(saved.layoutJson);
						void layout.applyPersisted(parsed, session);
					} catch {
						// A layout that does not parse is the same as none.
					}
				}
			})
			.catch(() => undefined);
	});

	// Changes push 500 ms after the last one, for the desk that changed.
	$effect(() => {
		const tick = dirty.current;
		const key = layout.dirtyKey.get();
		const session = sessionOfWorkspaceKey(key) ?? workspaceSession;
		if (!session || !handle || !tick) return;
		const timer = setTimeout(() => {
			void handle.client.layouts
				.save(session, versions.get(session) ?? 0, JSON.stringify(layout.persistedFor(key)))
				.then((saved) => versions.set(session, saved.version))
				.catch(() => undefined);
		}, 500);
		return () => clearTimeout(timer);
	});

	// --- The URL carries the open chat, so a reload lands straight on it. ---

	$effect(() => {
		const session = activeChatId ?? workspaceSession;
		const wanted = session ? `#/chat/${session}` : "";
		if (location.hash !== wanted) history.replaceState(null, "", wanted || location.pathname + location.search);
	});

	// --- The desktop's shortcuts. ---

	$effect(() =>
		windowShortcuts({
			"$mod+n": (event) => {
				event.preventDefault();
				startChat();
			},
			"$mod+b": (event) => {
				event.preventDefault();
				layout.toggleSidebar();
			},
			"$mod+w": (event) => {
				event.preventDefault();
				const pane = activePaneId ? (root ? findLeaf(root, activePaneId) : undefined) : root ? leaves(root)[0] : undefined;
				if (pane?.activeTabId) layout.closeTab(pane.id, pane.activeTabId);
			},
			"$mod+l": (event) => {
				event.preventDefault();
				composerFocus.requested++;
			},
		}),
	);

	// alt-1..9: the nth tab of the focused pane, as the desktop binds them.
	$effect(() => {
		const handlers: Record<string, (event: KeyboardEvent) => void> = {};
		for (const digit of [1, 2, 3, 4, 5, 6, 7, 8, 9]) {
			handlers[`alt-${digit}`] = (event) => {
				event.preventDefault();
				const pane = activePaneId ? (root ? findLeaf(root, activePaneId) : undefined) : undefined;
				const tab = pane?.tabs[digit - 1];
				if (pane && tab) {
					layout.selectPane(pane.id);
					layout.selectTab(pane.id, tabId(tab));
				}
			};
		}
		return windowShortcuts(handlers);
	});

	// Read the URL's chat before any effect can replace the hash.
	const chatFromUrl = /#\/chat\/([0-9a-f-]+)/.exec(location.hash)?.[1];
	let openedFromUrl = false;

	// A URL like #/chat/<id> opens straight onto that chat, with its real project
	// once the server's session list arrives.
	$effect(() => {
		if (!chatFromUrl || openedFromUrl || !handle) return;
		const stop = handle.sessions.subscribe(() => {
			if (!handle.sessions.find(chatFromUrl)) return;
			openedFromUrl = true;
			openChat(chatFromUrl);
			stop();
		});
		return stop;
	});

	/** Opens the new-chat card, with a project picked when the sidebar's plus names one. */
	function startChat(projectId?: string) {
		if (!handle) return;
		if (projectId !== undefined || !creating) handle.newChat.chooseProject(projectId ?? handle.newChat.choices.get().projectId);
		layout.startCreating();
	}

	const selectServer = layout.selectServer;
</script>

<div class="workspace">
	{#if !hidden}
		<Sidebar
			servers={$servers}
			{serverId}
			model={model.current}
			activeId={activeChatId}
			{toggles}
			storage={app.storage}
			account={{ name, email }}
			onselectserver={selectServer}
			onopen={openChat}
			sessions={handle?.sessions}
			onnew={startChat}
			onhide={() => layout.setSidebarHidden(true)}
			ondeleted={layout.closeIf}
			onsignout={() => app.account.signOut()}
		/>
	{:else}
		<span class="reveal"><IconButton icon="panel-left" label="Show sidebar" onclick={() => layout.setSidebarHidden(false)} /></span>
	{/if}
	<main class="desk">
		{#if root && handle}
			<PaneTree
				node={zoomedPaneId ? (findLeaf(root, zoomedPaneId) ?? root) : root}
				{layout}
				projects={model.current?.projects ?? []}
				{handle}
				{chatCwd}
				onopen={openChat}
			/>
		{/if}
	</main>
	{#if creating && handle}
		{#key handle.id}
			<NewChatCard {handle} onclose={layout.stopCreating} onopen={openChat} />
		{/key}
	{/if}
</div>

<style>
	.workspace {
		position: relative;
		display: flex;
		flex: none;
		height: 100vh;
		overflow: hidden;
	}

	.desk {
		display: flex;
		flex: 1;
		min-width: 0;
		overflow: hidden;
	}

	.reveal {
		position: absolute;
		top: 8px;
		left: 8px;
		z-index: 20;
	}
</style>
