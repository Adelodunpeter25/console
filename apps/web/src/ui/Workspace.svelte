<script lang="ts">
	import { app } from "../app.ts";
	import { PanelLeft } from "@lucide/svelte";
	import IconButton from "./components/IconButton.svelte";
	import NewChatCard from "./components/NewChatCard.svelte";
	import Sidebar from "./sidebar/Sidebar.svelte";
	import { windowShortcuts } from "./utils/shortcuts.ts";
	import { createToggles } from "./utils/toggles.svelte.ts";
	import { useReadable } from "./utils/use-readable.svelte.ts";
	import type { PaneView } from "./workspace/pane.ts";
	import Pane from "./workspace/Pane.svelte";

	let { name, email }: { name: string; email: string } = $props();

	const servers = app.servers;
	const toggles = createToggles(localStorage, "console.sidebar");

	let chosen = $state<string>();
	let view = $state<PaneView>();
	let creating = $state(false);
	let hidden = $state(false);

	// The first server that can be reached from a browser, until the user picks one.
	const serverId = $derived(
		chosen && $servers.some(({ id }) => id === chosen)
			? chosen
			: ($servers.find(({ url }) => url)?.id ?? $servers[0]?.id),
	);
	// A server gets a new handle when its address changes, so ask again with the list.
	const handle = $derived($servers && serverId ? app.server(serverId) : undefined);
	const model = useReadable(() => handle?.sessions);

	$effect(() =>
		windowShortcuts({
			"$mod+n": (event) => {
				event.preventDefault();
				startChat();
			},
			"$mod+b": (event) => {
				event.preventDefault();
				hidden = !hidden;
			},
		}),
	);

	/** Opens the new-chat card, with a project picked when the sidebar's plus names one. */
	function startChat(projectId?: string) {
		if (!handle) return;
		if (projectId !== undefined || !creating) handle.newChat.chooseProject(projectId ?? handle.newChat.choices.get().projectId);
		creating = true;
	}

	function selectServer(id: string) {
		chosen = id;
		view = undefined;
	}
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
		onopen={(sessionId) => (view = { kind: "chat", sessionId })}
		sessions={handle?.sessions}
		onnew={startChat}
		onhide={() => (hidden = true)}
		ondeleted={(id) => view?.kind === "chat" && view.sessionId === id && (view = undefined)}
		onsignout={() => app.account.signOut()}
	/>
	{:else}
		<span class="reveal"><IconButton icon={PanelLeft} label="Show sidebar" onclick={() => (hidden = false)} /></span>
	{/if}
	<Pane
		{view}
		{handle}
		cwd={model.current && handle?.sessions.items.find((item) => item.id === (view?.kind === "chat" ? view.sessionId : ""))?.cwd}
		onopen={(sessionId) => (view = { kind: "chat", sessionId })}
	/>
	{#if creating && handle}
		{#key handle.id}
			<NewChatCard {handle} onclose={() => (creating = false)} onopen={(sessionId) => (view = { kind: "chat", sessionId })} />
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
