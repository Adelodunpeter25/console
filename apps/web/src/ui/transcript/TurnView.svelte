<script lang="ts">
	import type { TurnView } from "$lib/index.ts";
	import FileChip from "../components/FileChip.svelte";
	import Markdown from "../components/Markdown.svelte";
	import UserBubble from "../components/UserBubble.svelte";
	import RunActivity from "./RunActivity.svelte";

	let {
		turn,
		last,
		onexpandcall,
	}: { turn: TurnView; last: boolean; onexpandcall?: (callId: string) => void } = $props();

	const CHIPS_FOLDED = 3;

	let showAllChips = $state(false);

	const texts = $derived(
		turn.responses.flatMap(({ parts }) =>
			parts.flatMap((part) => (part.type === "text" && part.text.trim() ? [part.text] : [])),
		),
	);
	const liveText = $derived(
		turn.live.flatMap((part) => (part.type === "text" && part.text.trim() ? [part.text] : [])),
	);
	const working = $derived(last && turn.run?.status === "working");
	const chips = $derived(showAllChips ? turn.changes : turn.changes.slice(0, CHIPS_FOLDED + (turn.changes.length === CHIPS_FOLDED + 1 ? 1 : 0)));
	const folded = $derived(turn.changes.length - chips.length);
</script>

<section class="turn">
	{#if turn.user}
		<UserBubble message={turn.user} />
	{:else if turn.wakeLabel}
		<p class="wake">{turn.wakeLabel}</p>
	{/if}

	{#if turn.run}
		<RunActivity run={turn.run} live={working} {onexpandcall} />
	{/if}

	{#each texts as text, index (index)}
		<Markdown {text} />
	{/each}
	{#each liveText as text, index (index)}
		<Markdown {text} streaming />
	{/each}

	{#if turn.changes.length}
		<div class="changes">
			{#each chips as change (change.path)}
				<FileChip path={change.path} additions={change.additions} deletions={change.deletions} />
			{/each}
			{#if folded > 0}
				<button type="button" class="fold" onclick={() => (showAllChips = true)}>+{folded} more</button>
			{:else if showAllChips && turn.changes.length > CHIPS_FOLDED + 1}
				<button type="button" class="fold" onclick={() => (showAllChips = false)}>Show less</button>
			{/if}
		</div>
	{/if}
</section>

<style>
	.turn {
		display: flex;
		flex-direction: column;
		gap: 14px;
	}

	.wake {
		margin: 0;
		font-size: 12px;
		color: var(--text-tertiary);
		text-align: center;
	}

	.changes {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
	}

	.fold {
		padding: 4px 9px;
		border: 1px solid var(--border);
		border-radius: 7px;
		background: transparent;
		font-size: 12px;
		color: var(--text-tertiary);
		cursor: pointer;
	}
</style>
