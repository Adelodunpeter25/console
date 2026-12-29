<script lang="ts">
	import type { Component } from "svelte";

	let {
		icon: Icon,
		label,
		shortcut,
		onclick,
	}: {
		icon: Component<{ size?: number }>;
		label: string;
		shortcut?: string;
		onclick?: () => void;
	} = $props();
</script>

<button type="button" class="action" {onclick}>
	<Icon size={15} />
	<span>{label}</span>
	{#if shortcut}<kbd>{shortcut}</kbd>{/if}
</button>

<style>
	.action {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		padding: 7px 8px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		font-size: 13px;
		color: var(--text-secondary);
		text-align: left;
		cursor: pointer;
	}

	.action:hover {
		background: var(--hover);
	}

	kbd {
		margin-left: auto;
		padding: 1px 5px;
		border: 1px solid var(--border);
		border-radius: 4px;
		font: inherit;
		font-size: 10.5px;
		color: var(--text-ghost);
	}
</style>
