<script lang="ts">
	import { CircleX, LoaderCircle } from "@lucide/svelte";
	import type { ToolCall, ToolResult } from "$lib/index.ts";
	import { resultText } from "$lib/shared/tool.ts";
	import { toolIcon } from "../utils/tool-icon.ts";
	import CodeBlock from "./CodeBlock.svelte";
	import Disclosure from "./Disclosure.svelte";

	let { call, result, onexpand }: { call: ToolCall; result?: ToolResult; onexpand?: () => void } =
		$props();

	let open = $state(false);

	const Icon = $derived(toolIcon(call.icon));
	const failed = $derived(result?.isError ?? false);
	const args = $derived(
		call.arguments === undefined || call.arguments === null ? "" : JSON.stringify(call.arguments, null, 2),
	);
	const output = $derived(result ? resultText(result.content) : "");

	$effect(() => {
		if (open) onexpand?.();
	});
</script>

<Disclosure bind:open>
	{#snippet header()}
		<span class="glyph"><Icon size={14} /></span>
		<span class="label">{call.label}</span>
		{#if call.summary}<span class="summary">{call.summary}</span>{/if}
		<span class="status">
			{#if failed}
				<span class="failed" title="Failed"><CircleX size={13} /></span>
			{:else if !result}
				<span class="spin" title="Running"><LoaderCircle size={13} /></span>
			{/if}
		</span>
	{/snippet}
	<div class="detail">
		{#if args && args !== "{}"}
			<span class="caption">Arguments</span>
			<CodeBlock code={args} />
		{/if}
		{#if output}
			<span class="caption">Result</span>
			<CodeBlock code={output} />
		{:else if result?.omittedSize}
			<span class="caption">Result omitted ({result.omittedSize} bytes)</span>
		{/if}
	</div>
</Disclosure>

<style>
	.glyph {
		display: flex;
		color: var(--text-tertiary);
	}

	.label {
		flex: none;
		font-weight: 500;
		color: var(--text-secondary);
	}

	.summary {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-family: var(--font-mono);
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

	.spin {
		display: flex;
		color: var(--accent);
		animation: spin 1s linear infinite;
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}

	.detail {
		display: flex;
		flex-direction: column;
		gap: 6px;
		margin-left: 8px;
		padding: 2px 0 6px 10px;
		border-left: 2px solid var(--border);
	}

	.caption {
		font-size: 11px;
		color: var(--text-tertiary);
	}
</style>
