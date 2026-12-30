<script lang="ts">
	import { app } from "../app.ts";
	import Icon from "./components/Icon.svelte";
	import IconButton from "./components/IconButton.svelte";
	import NewChatCard from "./components/NewChatCard.svelte";
	import Sidebar from "./sidebar/Sidebar.svelte";
	import { windowShortcuts } from "./utils/shortcuts.ts";
	import { createToggles } from "./utils/toggles.svelte.ts";
	import { useReadable } from "./utils/use-readable.svelte.ts";
	import Pane from "./workspace/Pane.svelte";

	let { name, email }: { name: string; email: string } = $props();

	const servers = app.servers;
	const toggles = createToggles(localStorage, "console.sidebar");

	const layout = app.layout;
	const shown = useReadable(() => layout.state);
	const chosen = $derived(shown.current?.serverId);
	const view = $derived(shown.current?.view);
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

	// Keeps the saved server, and with it the saved chat, only while that server is still the one shown.
	$effect(() => {
		if (serverId && serverId !== chosen) layout.selectServer(serverId);
	});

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
		}),
	);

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
		activeId={view?.kind === "chat" ? view.sessionId : undefined}
		{toggles}
		account={{ name, email }}
		onselectserver={selectServer}
		onopen={layout.openChat}
		sessions={handle?.sessions}
		onnew={startChat}
		onhide={() => layout.setSidebarHidden(true)}
		ondeleted={layout.closeIf}
		onsignout={() => app.account.signOut()}
	/>
	{:else}
		<span class="reveal"><IconButton icon="panel-left" label="Show sidebar" onclick={() => layout.setSidebarHidden(false)} /></span>
	{/if}
	<Pane
		{view}
		{handle}
		projects={model.current?.projects ?? []}
		{layout}
		chatCwd={model.current && handle?.sessions.items.find((item) => item.id === (view?.kind === "chat" ? view.sessionId : ""))?.cwd}
		onopen={layout.openChat}
	/>
	{#if creating && handle}
		{#key handle.id}
			<NewChatCard {handle} onclose={layout.stopCreating} onopen={layout.openChat} />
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

	.reveal {
		position: absolute;
		top: 8px;
		left: 8px;
		z-index: 20;
	}
</style>
