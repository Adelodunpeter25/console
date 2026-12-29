<script lang="ts">
	import type { ChatController } from "$lib/index.ts";
	import EmptyState from "../components/EmptyState.svelte";
	import Lightbox from "../components/Lightbox.svelte";
	import SelectionBar from "../components/SelectionBar.svelte";
	import { stickToBottom } from "../utils/stick-to-bottom.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import TranscriptSkeleton from "./TranscriptSkeleton.svelte";
	import TurnView from "./TurnView.svelte";

	let { chat }: { chat: ChatController } = $props();

	const view = useReadable(() => chat.transcript);
	const transcript = $derived(view.current);

	let column = $state<HTMLElement>();
	let preview = $state<string>();
</script>

<div class="scroll" {@attach stickToBottom}>
	<div class="column" bind:this={column}>
		{#if !transcript || transcript.loading}
			<TranscriptSkeleton />
		{:else if transcript.error && !transcript.turns.length}
			<EmptyState title="Could not open this chat" hint={transcript.error} />
		{:else}
			{#if transcript.hasMore}
				<button type="button" class="older" disabled={transcript.loadingOlder} onclick={() => chat.loadOlder()}>
					{transcript.loadingOlder ? "Loading…" : "Load earlier messages"}
				</button>
			{/if}
			{#each transcript.turns as turn, index (turn.key)}
				<TurnView
					{turn}
					last={index === transcript.turns.length - 1}
					onexpandcall={(id) => chat.loadToolCall(id)}
					onpreview={(url) => (preview = url)}
				/>
			{:else}
				<EmptyState title="Nothing here yet" hint="Send a message to start this chat." />
			{/each}
		{/if}
	</div>
</div>

<SelectionBar root={column} />
{#if preview}<Lightbox src={preview} onclose={() => (preview = undefined)} />{/if}

<style>
	.scroll {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 26px 24px 24px;
	}

	.column {
		display: flex;
		flex-direction: column;
		gap: 28px;
		width: 728px;
		max-width: 100%;
		margin: 0 auto;
		user-select: text;
	}

	.older {
		align-self: center;
		padding: 5px 12px;
		border: 1px solid var(--border);
		border-radius: 99px;
		background: transparent;
		font-size: 12px;
		color: var(--text-secondary);
		cursor: pointer;
	}
</style>
