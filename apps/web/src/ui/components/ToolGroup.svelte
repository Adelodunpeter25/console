<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { ToolCall, ToolResult } from "$lib/index.ts";
	import { toolIcon } from "../utils/tool-icon.ts";
	import Disclosure from "./Disclosure.svelte";
	import FileIcon from "./FileIcon.svelte";
	import ToolRow from "./ToolRow.svelte";

	/** Consecutive calls of one tool folded into a single row: "Read · 4 calls", opening to the calls. */
	let {
		entries,
		onexpand,
	}: { entries: { id: string; call: ToolCall; result?: ToolResult }[]; onexpand?: (callId: string) => void } = $props();

	let open = $state(false);

	const first = $derived(entries[0].call);
	const glyphName = $derived(toolIcon(first.icon));
	const failed = $derived(entries.some(({ result }) => result?.isError));
	const complete = $derived(entries.every(({ result }) => result));
	const isScript = $derived(first.icon === "code");
</script>

<div class="group">
	<Disclosure bind:open>
		{#snippet glyph()}
			<span class="glyph">
				{#if isScript}<FileIcon iconKey="javascript" size={13} />{:else}<Icon name={glyphName} size={13} />{/if}
			</span>
		{/snippet}
		{#snippet header()}
			<span class="label">{first.label}</span>
			<span class="count">· {entries.length} calls</span>
			<span class="status">
				{#if failed}<span class="failed" title="Failed"><Icon name="circle-x" size={13} /></span>
				{:else if !complete}<span class="spin" title="Running"><Icon name="loader-circle" size={13} /></span>
				{:else}<span class="done" title="Done"><Icon name="circle-check" size={13} /></span>{/if}
			</span>
		{/snippet}
		<div class="calls">
			{#each entries as entry (entry.id)}
				<ToolRow call={entry.call} result={entry.result} onexpand={() => onexpand?.(entry.call.id)} />
			{/each}
		</div>
	</Disclosure>
</div>

<style>
	.glyph {
		display: flex;
		width: 13px;
		color: var(--text-tertiary);
	}

	.label {
		flex: none;
		font-weight: 500;
		color: var(--text-secondary);
	}

	.count {
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.status {
		display: flex;
		margin-left: auto;
	}

	.failed {
		display: flex;
		color: var(--danger);
	}

	.done {
		display: flex;
		color: var(--success);
	}

	.spin {
		display: flex;
		color: var(--text-tertiary);
		animation: spin 1s linear infinite;
	}

	.calls {
		padding-left: 10px;
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
