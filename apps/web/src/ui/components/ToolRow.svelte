<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { ToolCall, ToolResult } from "$lib/index.ts";
	import { TOOL_KIND } from "$lib/core/types/agent.ts";
	import { argumentPath, resultText } from "$lib/shared/tool.ts";
	import { toolIcon } from "../utils/tool-icon.ts";
	import CodeBlock from "./CodeBlock.svelte";
	import Disclosure from "./Disclosure.svelte";
	import { useChat } from "../utils/chat-context.ts";
	import DiffBlock from "./DiffBlock.svelte";
	import FileIcon from "./FileIcon.svelte";
	import Markdown from "./Markdown.svelte";
	import ReadResult from "./ReadResult.svelte";

	let { call, result, onexpand }: { call: ToolCall; result?: ToolResult; onexpand?: () => void } =
		$props();

	let open = $state(false);

	const chat = useChat();
	// The server's record of what an edit or write changed is authoritative: arguments are never diffed here.
	const changes = $derived(
		(call.kindFlags & (TOOL_KIND.edit | TOOL_KIND.write)) !== 0 ? (chat?.changesOf?.(call.id) ?? []) : [],
	);
	const added = $derived(changes.reduce((sum, change) => sum + change.additions, 0));
	const removed = $derived(changes.reduce((sum, change) => sum + change.deletions, 0));
	const isRead = $derived((call.kindFlags & TOOL_KIND.read) !== 0);
	const isSubagent = $derived((call.kindFlags & TOOL_KIND.subagent) !== 0);

	const glyphName = $derived(toolIcon(call.icon));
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
			{:else}<Icon name={glyphName} size={13} />{/if}
		</span>
	{/snippet}
	{#snippet header()}
		<span class="label">{call.label}</span>
		{#if summary && summary !== call.label}<span class="summary">{summary}</span>{/if}
		{#if changes.length}<span class="counts"><span class="plus">+{added}</span><span class="minus">-{removed}</span></span>{/if}
		<span class="status">
			{#if failed}
				<span class="failed" title="Failed"><Icon name="circle-x" size={13} /></span>
			{:else if !result}
				<span class="spin" title="Running"><Icon name="loader-circle" size={13} /></span>
			{:else}
				<span class="done" title="Done"><Icon name="circle-check" size={13} /></span>
			{/if}
		</span>
	{/snippet}
	<div class="detail">
		{#each changes as change (change.path + change.turnIndex)}
			<DiffBlock {change} />
		{/each}
		{#if inner.length}
			<span class="caption">Calls</span>
			<CodeBlock code={inner.map((c) => `${c.isError ? "✗" : "›"} ${c.summary}`).join("\n")} />
		{:else if !changes.length && args && args !== "{}"}
			<span class="caption">Arguments</span>
			<CodeBlock code={loading && call.argumentsMessageId ? "Loading…" : args} />
		{/if}
		{#if output}
			<span class="caption">{inner.length ? "Output" : "Result"}</span>
			{#if isRead && !inner.length}
				<ReadResult raw={output} {path} />
			{:else if isSubagent}
				<div class="subagent"><Markdown text={output} /></div>
			{:else}
				<CodeBlock code={output} />
			{/if}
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

	.counts {
		display: flex;
		gap: 4px;
		font-size: 10px;
		font-weight: 600;
	}

	.plus {
		color: var(--success);
	}

	.minus {
		color: var(--danger);
	}

	.subagent {
		color: var(--text-secondary);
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
