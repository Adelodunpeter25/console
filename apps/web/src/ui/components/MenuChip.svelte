<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { Snippet } from "svelte";

	let {
		label,
		icon,
		selected = false,
		height = 24,
		...rest
	}: { label: string; icon?: Snippet; selected?: boolean; height?: number; [key: string]: unknown } = $props();
</script>

<button type="button" class={["chip", selected && "selected"]} style:height="{height}px" {...rest}>
	{@render icon?.()}
	<span class="label">{label}</span>
	<Icon name="chevron-down" size={12} />
</button>

<style>
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 0 8px;
		border: 1px solid var(--border-strong);
		border-radius: 7px;
		background: var(--composer);
		font-size: 11.5px;
		color: var(--text-secondary);
		cursor: pointer;
		max-width: 220px;
	}

	.chip:hover,
	.selected {
		background: var(--hover);
	}

	.label {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
