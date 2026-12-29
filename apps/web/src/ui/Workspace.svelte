<script lang="ts">
	import { app } from "../app.ts";
	import Sidebar from "./sidebar/Sidebar.svelte";
	import { createToggles } from "./utils/toggles.svelte.ts";
	import { useReadable } from "./utils/use-readable.svelte.ts";

	let { name, email }: { name: string; email: string } = $props();

	const servers = app.servers;
	const toggles = createToggles(localStorage, "console.sidebar");

	let chosen = $state<string>();
	let activeId = $state<string>();

	// The first server that can be reached from a browser, until the user picks one.
	const serverId = $derived(
		chosen && $servers.some(({ id }) => id === chosen)
			? chosen
			: ($servers.find(({ url }) => url)?.id ?? $servers[0]?.id),
	);
	// A server gets a new handle when its address changes, so ask again with the list.
	const handle = $derived($servers && serverId ? app.server(serverId) : undefined);
	const model = useReadable(() => handle?.sessions);
</script>

<div class="workspace">
	<Sidebar
		servers={$servers}
		{serverId}
		model={model.current}
		{activeId}
		{toggles}
		account={{ name, email }}
		onselectserver={(id) => (chosen = id)}
		onopen={(id) => (activeId = id)}
		onsignout={() => app.account.signOut()}
	/>
	<main class="chat"></main>
</div>

<style>
	.workspace {
		display: flex;
		flex: 1;
		min-height: 100vh;
	}

	.chat {
		flex: 1;
		min-width: 0;
		background: var(--chat-canvas);
	}
</style>
