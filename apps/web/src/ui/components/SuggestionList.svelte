<script lang="ts">
	import { Bot, CornerDownRight, MessageSquare, Slash } from "@lucide/svelte";
	import type { Suggestion } from "$lib/index.ts";
	import FileIcon from "./FileIcon.svelte";
	import ProviderIcon from "./ProviderIcon.svelte";

	let {
		items,
		active,
		onpick,
	}: { items: readonly Suggestion[]; active: number; onpick: (index: number) => void } = $props();

	const title = (item: Suggestion) =>
		item.kind === "file" ? item.file.relativePath || item.file.absolutePath
		: item.kind === "slash" ? `/${item.command.name}`
		: item.kind === "chat" ? item.session.title || "Untitled chat"
		: item.model.id;
	const detail = (item: Suggestion) =>
		item.kind === "slash" ? item.command.description : item.kind === "model" ? item.model.provider : undefined;

	$effect(() => {
		document.querySelector(`[data-suggestion="${active}"]`)?.scrollIntoView({ block: "nearest" });
	});
</script>

<ul class="list" role="listbox">
	{#each items as item, index (index)}
		<li role="option" aria-selected={index === active} data-suggestion={index}>
			<button type="button" class={["row", index === active && "active"]} onmousedown={(e) => e.preventDefault()} onclick={() => onpick(index)}>
				<span class="glyph">
					{#if item.kind === "file"}<FileIcon path={item.file.relativePath} size={14} />
					{:else if item.kind === "slash"}<Slash size={14} />
					{:else if item.kind === "chat"}<MessageSquare size={14} />
					{:else}<ProviderIcon provider={item.model.provider} size={14} />{/if}
				</span>
				<span class="title">{title(item)}</span>
				{#if detail(item)}<span class="detail">{detail(item)}</span>{/if}
			</button>
		</li>
	{:else}
		<li class="empty">Nothing matches</li>
	{/each}
</ul>

<style>
	.list {
		margin: 0;
		padding: 5px;
		list-style: none;
		max-height: 260px;
		overflow-y: auto;
	}

	.row {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		height: 30px;
		padding: 0 8px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		text-align: left;
		font-size: 12.5px;
		color: var(--text);
		cursor: pointer;
	}

	.active {
		background: var(--hover);
	}

	.glyph {
		display: flex;
		width: 14px;
		color: var(--text-tertiary);
	}

	.title {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.detail {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 11.5px;
		color: var(--text-ghost);
	}

	.empty {
		padding: 8px;
		font-size: 12px;
		color: var(--text-tertiary);
	}
</style>
