<script lang="ts">
	import type { ServerHandle } from "$lib/index.ts";
	import EmptyState from "../components/EmptyState.svelte";
	import type { PaneView } from "./pane.ts";
	import Chat from "./Chat.svelte";

	let {
		view,
		handle,
		cwd,
		onopen,
	}: { view?: PaneView; handle?: ServerHandle; cwd?: string; onopen?: (sessionId: string) => void } = $props();

	const chat = $derived(view?.kind === "chat" && handle ? handle.openChat(view.sessionId) : undefined);
</script>

<main class="pane">
	{#if chat && handle}
		{#key chat.sessionId}
			<Chat {chat} {handle} {cwd} {onopen} />
		{/key}
	{:else}
		<EmptyState title="No chat open" hint="Pick a chat from the sidebar to read it." />
	{/if}
</main>

<style>
	.pane {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
		background: var(--chat-canvas);
	}
</style>
