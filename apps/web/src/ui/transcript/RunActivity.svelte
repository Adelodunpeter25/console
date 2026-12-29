<script lang="ts">
	import type { ToolCall, ToolResult, TurnRun } from "$lib/index.ts";
	import { formatWorkingElapsed } from "$lib/shared/time.ts";
	import Disclosure from "../components/Disclosure.svelte";
	import Markdown from "../components/Markdown.svelte";
	import ThinkingBlock from "../components/ThinkingBlock.svelte";
	import ToolGroup from "../components/ToolGroup.svelte";
	import ToolRow from "../components/ToolRow.svelte";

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

	/** Consecutive calls of one tool are one row, as on the desktop; thinking and text break a run of them. */
	type Step =
		| { kind: "event"; event: (typeof run.events)[number] }
		| { kind: "group"; id: string; entries: { id: string; call: ToolCall; result?: ToolResult }[] };
	const rows = $derived.by(() => {
		const out: Step[] = [];
		for (const event of shown) {
			const last = out.at(-1);
			if (event.type === "toolCall" && last?.kind === "event" && last.event.type === "toolCall" && last.event.call.name === event.call.name) {
				out[out.length - 1] = { kind: "group", id: last.event.id, entries: [last.event, event] };
			} else if (event.type === "toolCall" && last?.kind === "group" && last.entries[0].call.name === event.call.name) {
				last.entries.push(event);
			} else out.push({ kind: "event", event });
		}
		return out;
	});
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
		{#each rows as step, index (step.kind === "group" ? step.id : step.event.id)}
			{#if step.kind === "group"}
				<ToolGroup entries={step.entries} onexpand={onexpandcall} />
			{:else if step.event.type === "thinking"}
				<ThinkingBlock text={step.event.text} streaming={working && index === rows.length - 1} />
			{:else if step.event.type === "text"}
				<Markdown text={step.event.text} />
			{:else}
				<ToolRow call={step.event.call} result={step.event.result} onexpand={() => step.event.type === "toolCall" && onexpandcall?.(step.event.call.id)} />
			{/if}
		{/each}
	</div>
{/snippet}

{#if working}
	<div class="live">
		{@render steps()}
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
