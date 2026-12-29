<script lang="ts">
	import type { TurnRun } from "$lib/index.ts";
	import { formatWorkingElapsed } from "$lib/shared/time.ts";
	import Disclosure from "../components/Disclosure.svelte";
	import Markdown from "../components/Markdown.svelte";
	import ThinkingBlock from "../components/ThinkingBlock.svelte";
	import ToolRow from "../components/ToolRow.svelte";
	import WorkingIndicator from "../components/WorkingIndicator.svelte";

	let {
		run,
		live = false,
		onexpandcall,
	}: { run: TurnRun; live?: boolean; onexpandcall?: (callId: string) => void } = $props();

	const VISIBLE_TAIL = 40;

	let open = $state(false);
	let showAll = $state(false);

	const working = $derived(live && run.status === "working");
	const calls = $derived(run.events.filter((event) => event.type === "toolCall").length);
	const hidden = $derived(showAll ? 0 : Math.max(0, run.events.length - VISIBLE_TAIL));
	const shown = $derived(run.events.slice(hidden));
	const summary = $derived(
		run.status === "aborted"
			? "Stopped"
			: run.status === "error"
				? "Ended with an error"
				: `Worked for ${formatWorkingElapsed(run.elapsedMs / 1000)}`,
	);
</script>

{#snippet steps()}
	<div class="steps">
		{#if hidden}
			<button type="button" class="more" onclick={() => (showAll = true)}>
				Show {hidden} earlier steps
			</button>
		{/if}
		{#each shown as event (event.id)}
			{#if event.type === "thinking"}
				<ThinkingBlock text={event.text} />
			{:else if event.type === "text"}
				<Markdown text={event.text} />
			{:else}
				<ToolRow call={event.call} result={event.result} onexpand={() => onexpandcall?.(event.call.id)} />
			{/if}
		{/each}
	</div>
{/snippet}

{#if working}
	<div class="live">
		{@render steps()}
		{#if run.startedAt}<WorkingIndicator startedAt={run.startedAt} />{/if}
	</div>
{:else if run.events.length}
	<Disclosure bind:open>
		{#snippet header()}
			<span>{summary}</span>
			{#if calls}<span class="count">· {calls} {calls === 1 ? "tool call" : "tool calls"}</span>{/if}
		{/snippet}
		{@render steps()}
	</Disclosure>
{/if}

<style>
	.live {
		display: flex;
		flex-direction: column;
		gap: 8px;
	}

	.steps {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.count {
		color: var(--text-ghost);
	}

	.more {
		align-self: flex-start;
		padding: 4px 2px;
		border: 0;
		background: transparent;
		font-size: 11.5px;
		color: var(--accent);
		cursor: pointer;
	}
</style>
