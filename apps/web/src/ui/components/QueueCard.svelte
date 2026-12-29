<script lang="ts">
	import { ArrowUp, Paperclip, Pencil, Trash2 } from "@lucide/svelte";
	import type { QueuedPrompt } from "$lib/index.ts";
	import { splitMentions } from "../utils/mentions.ts";

	let {
		prompt,
		onedit,
		ondelete,
		onsteer,
	}: { prompt: QueuedPrompt; onedit: () => void; ondelete: () => void; onsteer: () => void } = $props();

	// One line: cut at the first line break or the character limit, as the desktop does.
	const preview = $derived.by(() => {
		const text = (prompt.displayText || prompt.prompt).trimStart();
		const firstEnd = text.includes("\n") ? text.indexOf("\n") : text.length;
		const more = text.slice(firstEnd).trim().length > 0;
		const limit = more ? 70 : 90;
		const chars = [...text.slice(0, firstEnd)];
		const cut = chars.length > limit;
		const shown = chars.slice(0, limit).join("").trimEnd();
		return cut || more ? `${shown}...` : shown;
	});
	const segments = $derived(splitMentions(preview, []));
	const extra = $derived(Math.max(prompt.attachments.length - 1, 0));
</script>

<div class="card">
	<div class="lead">
		{#if prompt.attachments.length}
			<span class="thumb"><Paperclip size={11} /></span>
			{#if extra}<span class="more">+{extra}</span>{/if}
		{/if}
		<span class="text">{#each segments as segment, index (index)}{segment.type === "text" ? segment.text : segment.label}{/each}</span>
	</div>
	<div class="actions">
		<button type="button" title="Edit prompt" aria-label="Edit prompt" onclick={onedit}><Pencil size={12} /></button>
		<button type="button" title="Delete prompt" aria-label="Delete prompt" onclick={ondelete}><Trash2 size={12} /></button>
		<button type="button" title="Send now" aria-label="Send now" onclick={onsteer}><ArrowUp size={12} /></button>
	</div>
</div>

<style>
	.card {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		width: 100%;
		max-width: 728px;
		padding: 8px 12px;
		border: 1px solid var(--border-strong);
		border-radius: 8px;
		background: var(--composer);
		box-shadow: 0 1px 2px rgba(0, 0, 0, 0.4);
	}

	.lead {
		display: flex;
		align-items: center;
		flex: 1;
		min-width: 0;
		gap: 8px;
	}

	.thumb {
		display: flex;
		flex: none;
		color: var(--text-tertiary);
	}

	.more {
		flex: none;
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.text {
		flex: 1;
		min-width: 0;
		height: 18px;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		font-size: 13px;
		line-height: 18px;
	}

	.actions {
		display: flex;
		flex: none;
		gap: 2px;
	}

	.actions button {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 24px;
		height: 24px;
		padding: 0;
		border: 0;
		border-radius: 5px;
		background: transparent;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.actions button:hover {
		background: var(--hover);
	}

	.actions button:active {
		background: var(--overlay-strong);
	}
</style>
