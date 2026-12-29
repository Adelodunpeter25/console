<script lang="ts">
	import type { Snippet } from "svelte";
	import type { ChatController, SessionPrompt } from "$lib/index.ts";
	import EmptyState from "../components/EmptyState.svelte";
	import Lightbox from "../components/Lightbox.svelte";
	import PromptJump from "../components/PromptJump.svelte";
	import SelectionBar from "../components/SelectionBar.svelte";
	import { type ScrollFollow, stickToBottom } from "../utils/stick-to-bottom.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import TranscriptSkeleton from "./TranscriptSkeleton.svelte";
	import TurnView from "./TurnView.svelte";

	let { chat, pills }: { chat: ChatController; pills?: Snippet } = $props();

	const view = useReadable(() => chat.transcript);
	const transcript = $derived(view.current);

	let column = $state<HTMLElement>();
	let preview = $state<string>();
	let atBottom = $state(true);
	let follower: ScrollFollow | undefined;
	let prompts = $state.raw<SessionPrompt[]>([]);
	let hovered = $state(false);

	async function loadPrompts() {
		try {
			prompts = await chat.prompts();
		} catch {
			// The list stays as it was; the popup keeps its last rows.
		}
	}

	function jump(promptId: string) {
		const target = document.querySelector(`[data-prompt-id="${CSS.escape(promptId)}"]`);
		target?.scrollIntoView({ behavior: "smooth", block: "start" });
	}
</script>

<div class="frame" role="presentation" onpointerenter={() => (hovered = true)} onpointerleave={() => (hovered = false)}>
<div class="scroll" {@attach stickToBottom((value) => (atBottom = value), (value) => (follower = value))}>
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

	<div class="overlay">
		<div class="overlay-column">
			<div class="pills">{@render pills?.()}</div>
			<PromptJump {prompts} {atBottom} visible={hovered} onrequest={loadPrompts} onjump={jump} ondown={() => follower?.follow()} />
		</div>
	</div>
</div>

<SelectionBar root={column} />
{#if preview}<Lightbox src={preview} onclose={() => (preview = undefined)} />{/if}

<style>
	.frame {
		position: relative;
		display: flex;
		flex: 1;
		min-height: 0;
	}

	.overlay {
		position: absolute;
		right: 0;
		bottom: 10px;
		left: 0;
		height: 31px;
		padding: 0 20px;
		pointer-events: none;
	}

	.overlay-column {
		position: relative;
		width: 768px;
		max-width: 100%;
		height: 31px;
		margin: 0 auto;
	}

	.pills {
		position: absolute;
		inset: 0;
		padding-right: 96px;
		pointer-events: auto;
	}

	.overlay-column :global(.zone),
	.overlay-column :global(.backdrop) {
		pointer-events: auto;
	}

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
