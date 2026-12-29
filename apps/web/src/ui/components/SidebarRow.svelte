<script lang="ts">
	import { Pencil } from "@lucide/svelte";
	import type { RowStatus } from "$lib/shared/session-groups.ts";
	import StatusIcon from "./StatusIcon.svelte";

	let {
		title,
		status,
		active = false,
		settled = false,
		pending = false,
		draft = false,
		onclick,
	}: {
		title: string;
		status: RowStatus;
		active?: boolean;
		settled?: boolean;
		/** The server is still choosing a name. */
		pending?: boolean;
		draft?: boolean;
		onclick: () => void;
	} = $props();
</script>

<button type="button" class={["row", active && "active"]} {onclick}>
	<StatusIcon {status} {settled} />
	<span class={["title", pending && "pending"]}>{pending ? "Generating title…" : title}</span>
	{#if draft}
		<span class="draft" title="Unsent draft"><Pencil size={12} /></span>
	{/if}
</button>

<style>
	.row {
		display: flex;
		align-items: center;
		gap: 6px;
		width: 100%;
		min-height: 36px;
		padding: 6px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		text-align: left;
		cursor: default;
	}

	.row:hover,
	.active {
		background: var(--hover);
	}

	.title {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 13.5px;
		font-weight: 500;
		color: var(--text-tertiary);
	}

	.active .title {
		color: var(--text);
	}

	.pending {
		font-style: italic;
	}

	.draft {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 20px;
		height: 20px;
		color: var(--text-tertiary);
	}
</style>
