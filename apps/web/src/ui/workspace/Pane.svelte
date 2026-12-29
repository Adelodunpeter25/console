<script lang="ts">
	import type { ServerHandle } from "$lib/index.ts";
	import EmptyState from "../components/EmptyState.svelte";
	import ChatTranscript from "../transcript/ChatTranscript.svelte";
	import type { PaneView } from "./pane.ts";

	let { view, handle }: { view?: PaneView; handle?: ServerHandle } = $props();

	const chat = $derived(view?.kind === "chat" && handle ? handle.openChat(view.sessionId) : undefined);
</script>

<main class="pane">
	{#if chat}
		{#key chat.sessionId}
			<ChatTranscript {chat} />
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
		background: var(--chat-canvas);
	}
</style>
