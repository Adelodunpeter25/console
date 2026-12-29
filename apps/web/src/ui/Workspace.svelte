<script lang="ts">
	import { app } from "../app.ts";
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

	// The first server that can be reached from a browser, until the user picks one.
	const serverId = $derived(
		chosen && $servers.some(({ id }) => id === chosen)
			? chosen
			: ($servers.find(({ url }) => url)?.id ?? $servers[0]?.id),
	);
	// A server gets a new handle when its address changes, so ask again with the list.
	const handle = $derived($servers && serverId ? app.server(serverId) : undefined);
	const model = useReadable(() => handle?.sessions);

	$effect(() => windowShortcuts({ "$mod+n": (event) => { event.preventDefault(); if (handle) creating = true; } }));

	function selectServer(id: string) {
		chosen = id;
		view = undefined;
	}
</script>

<div class="workspace">
	<Sidebar
		servers={$servers}
		{serverId}
		model={model.current}
		activeId={view?.kind === "chat" ? view.sessionId : undefined}
		{toggles}
		account={{ name, email }}
		onselectserver={selectServer}
		onopen={(sessionId) => (view = { kind: "chat", sessionId })}
		onnew={() => (creating = !!handle)}
		onsignout={() => app.account.signOut()}
	/>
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
</style>
