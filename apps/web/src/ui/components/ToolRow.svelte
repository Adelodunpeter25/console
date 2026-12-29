<script lang="ts">
	import { CircleCheck, CircleX, LoaderCircle } from "@lucide/svelte";
	import type { ToolCall, ToolResult } from "$lib/index.ts";
	import { TOOL_KIND } from "$lib/core/types/agent.ts";
	import { argumentPath, resultText } from "$lib/shared/tool.ts";
	import { toolIcon } from "../utils/tool-icon.ts";
	import CodeBlock from "./CodeBlock.svelte";
	import Disclosure from "./Disclosure.svelte";
	import FileIcon from "./FileIcon.svelte";

	let { call, result, onexpand }: { call: ToolCall; result?: ToolResult; onexpand?: () => void } =
		$props();

	let open = $state(false);

	const Icon = $derived(toolIcon(call.icon));
	const failed = $derived(result?.isError ?? false);
	const path = $derived((call.kindFlags & TOOL_KIND.fileTarget) !== 0 ? argumentPath(call.arguments) : undefined);
	// A code script is drawn as a JavaScript file, in color.
	const isScript = $derived(call.icon === "code");
	const inner = $derived(result?.calls ?? []);
	const summary = $derived(
		inner.length
			? inner.length === 1
				? inner[0].summary
				: `${inner[0].summary} +${inner.length - 1} more`
			: call.summary,
	);
	const args = $derived(
		call.arguments === undefined || call.arguments === null ? "" : JSON.stringify(call.arguments, null, 2),
	);
	const output = $derived(result ? resultText(result.content) : "");
	const loading = $derived(call.argumentsMessageId !== undefined || (result?.resultMessageId !== undefined && !output));

	$effect(() => {
		if (open) onexpand?.();
	});
</script>

<Disclosure bind:open>
	{#snippet glyph()}
		<span class="glyph">
			{#if isScript}<FileIcon iconKey="javascript" size={13} />
			{:else if path}<FileIcon {path} size={13} />
			{:else}<Icon size={13} />{/if}
		</span>
	{/snippet}
	{#snippet header()}
		<span class="label">{call.label}</span>
		{#if summary && summary !== call.label}<span class="summary">{summary}</span>{/if}
		<span class="status">
			{#if failed}
				<span class="failed" title="Failed"><CircleX size={13} /></span>
			{:else if !result}
				<span class="spin" title="Running"><LoaderCircle size={13} /></span>
			{:else}
				<span class="done" title="Done"><CircleCheck size={13} /></span>
			{/if}
		</span>
	{/snippet}
	<div class="detail">
		{#if inner.length}
			<span class="caption">Calls</span>
			<CodeBlock code={inner.map((c) => `${c.isError ? "✗" : "›"} ${c.summary}`).join("\n")} />
		{:else if args && args !== "{}"}
			<span class="caption">Arguments</span>
			<CodeBlock code={loading && call.argumentsMessageId ? "Loading…" : args} />
		{/if}
		{#if output}
			<span class="caption">{inner.length ? "Output" : "Result"}</span>
			<CodeBlock code={output} />
		{:else if result?.omittedSize}
			<span class="caption">{result.resultMessageId ? "Loading…" : `Result omitted (${result.omittedSize} bytes)`}</span>
		{/if}
	</div>
</Disclosure>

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

	.done {
		display: flex;
		color: var(--success);
	}

	.spin {
		display: flex;
		color: var(--text-tertiary);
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
