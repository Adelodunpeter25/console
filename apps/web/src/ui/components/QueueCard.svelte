<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { QueuedPrompt } from "$lib/index.ts";
	import { resolveDisplay } from "$lib/core/types/agent.ts";
	import { mentionKind } from "$lib/shared/composer/mentions.ts";
	import { splitMentions } from "../utils/mentions.ts";
	import MentionIcon from "./MentionIcon.svelte";

	let {
		prompt,
		onedit,
		ondelete,
		onsteer,
	}: { prompt: QueuedPrompt; onedit: () => void; ondelete: () => void; onsteer: () => void } = $props();

	// One line, as the desktop cuts it: at the first line break or the character limit. The chips inside
	// it stay; one that would be cut through goes.
	const shown = $derived.by(() => {
		const resolved = resolveDisplay(prompt.prompt, prompt.contextFiles);
		const text = prompt.displayText || resolved.displayText;
		const offset = text.length - text.trimStart().length;
		const trimmed = text.slice(offset);
		const firstEnd = trimmed.includes("\n") ? trimmed.indexOf("\n") : trimmed.length;
		const more = trimmed.slice(firstEnd).trim().length > 0;
		const chars = [...trimmed.slice(0, firstEnd)];
		const limit = more ? 70 : 90;
		const cutAt = chars.length > limit ? chars.slice(0, limit).join("").length : firstEnd;
		const line = trimmed.slice(0, cutAt).trimEnd();
		const mentions = resolved.mentions
			.filter((m) => !("kind" in m && m.kind === "file_comment") && m.start >= offset && m.end - offset <= line.length)
			.map((m) => ({ ...m, start: m.start - offset, end: m.end - offset }));
		return { text: cutAt < firstEnd || more ? `${line}...` : line, mentions };
	});
	const segments = $derived(splitMentions(shown.text, shown.mentions));

	const chipName = (path: string, label: string) =>
		mentionKind(path) === "file" || mentionKind(path) === "image" ? label : label.slice(1);
	const extra = $derived(Math.max(prompt.attachments.length - 1, 0));
</script>

<div class="card">
	<div class="lead">
		{#if prompt.attachments.length}
			<span class="thumb"><Icon name="paperclip" size={11} /></span>
			{#if extra}<span class="more">+{extra}</span>{/if}
		{/if}
		<span class="text">{#each segments as segment, index (index)}{#if segment.type === "chip"}<span class="chip"><MentionIcon path={segment.path} size={11} /><span class="label">{chipName(segment.path, segment.label)}</span></span>{:else}{segment.text}{/if}{/each}</span>
	</div>
	<div class="actions">
		<button type="button" title="Edit prompt" aria-label="Edit prompt" onclick={onedit}><Icon name="pencil" size={12} /></button>
		<button type="button" title="Delete prompt" aria-label="Delete prompt" onclick={ondelete}><Icon name="trash-bin-minimalistic" size={12} /></button>
		<button type="button" title="Send now" aria-label="Send now" onclick={onsteer}><Icon name="arrow-up" size={12} /></button>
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

	.chip {
		display: inline-flex;
		vertical-align: bottom;
		align-items: center;
		gap: 4px;
		max-width: 100%;
		padding: 0 6px;
		border: 1px solid rgba(226, 121, 91, 0.28);
		border-radius: 4px;
		background: rgba(226, 121, 91, 0.1);
		font-size: 12.5px;
		line-height: 16px;
		color: var(--accent);
	}

	.label {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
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
