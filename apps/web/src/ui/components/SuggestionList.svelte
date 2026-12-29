<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { Suggestion } from "$lib/index.ts";
	import { formatModelName } from "$lib/shared/format.ts";
	import FileIcon from "./FileIcon.svelte";
	import ProviderIcon from "./ProviderIcon.svelte";
	import { providerColor } from "../utils/provider-icons.ts";

	/** The composer's suggestion popup, as the desktop draws it: one row per match, the chosen row lit. */
	let {
		items,
		active,
		loading = false,
		tall = false,
		onpick,
	}: { items: readonly Suggestion[]; active: number; loading?: boolean; tall?: boolean; onpick: (index: number) => void } = $props();

	let list = $state<HTMLElement>();

	// Follow the chosen row, but only when it or the list changed, so wheel scrolling is left alone.
	$effect(() => {
		active;
		items;
		list?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
	});
</script>

<div class="popup" style:max-height={tall ? "340px" : undefined} bind:this={list} role="listbox" aria-label="Suggestions">
	{#if loading && items.length === 0}<div class="searching">Searching…</div>{/if}
	{#each items as item, index (index)}
		<button
			type="button"
			role="option"
			aria-selected={index === active}
			data-index={index}
			class={["row", index === active && "active"]}
			onmousedown={(event) => event.preventDefault()}
			onclick={() => onpick(index)}
		>
			{#if item.kind === "slash"}
				<span class="name">{item.command.name}</span>
				{#if item.command.description}<span class="description">{item.command.description}</span>{/if}
			{:else if item.kind === "chat"}
				<span class="glyph"><Icon name="chat-round-line" size={13} /></span>
				<span class="name grow">{item.session.title}</span>
			{:else if item.kind === "model"}
				<span class="glyph" style:color={providerColor(item.model.provider)}><ProviderIcon provider={item.model.provider} size={13} /></span>
				<span class="name grow">{item.model.id}</span>
				<span class="detail">{item.model.provider} · {formatModelName(item.model.id)}</span>
			{:else}
				<span class="glyph">
					{#if item.file.isDir}<Icon name="folder" size={13} />{:else}<FileIcon path={item.file.relativePath || item.file.absolutePath} size={13} />{/if}
				</span>
				<span class="path grow">{item.file.relativePath || item.file.absolutePath}</span>
			{/if}
		</button>
	{/each}
</div>

<style>
	.popup {
		display: flex;
		flex-direction: column;
		gap: 2px;
		max-height: 220px;
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 4px;
		border: 1px solid var(--border-strong);
		border-radius: 10px;
		background: var(--menu);
		box-shadow: 0 20px 40px rgba(0, 0, 0, 0.5);
	}

	.searching {
		display: flex;
		align-items: center;
		height: 30px;
		padding: 0 8px;
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.row {
		display: flex;
		align-items: center;
		flex: none;
		gap: 8px;
		min-height: 28px;
		padding: 4px 8px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		text-align: left;
		cursor: default;
	}

	.row:hover:not(.active) {
		background: var(--overlay);
	}

	.active {
		background: var(--overlay-strong);
	}

	.glyph {
		display: flex;
		flex: none;
		color: var(--text-tertiary);
	}

	.name {
		flex: none;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12.5px;
		font-weight: 600;
		color: var(--text-secondary);
	}

	.path {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12.5px;
		color: var(--text-secondary);
	}

	.grow {
		flex: 1;
	}

	.description {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.detail {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.active .name,
	.active .path {
		color: var(--text);
	}
</style>
