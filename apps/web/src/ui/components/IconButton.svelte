<script lang="ts">
	import type { Component } from "svelte";

	let {
		icon: Icon,
		label,
		onclick,
	}: { icon: Component<{ size?: number }>; label: string; onclick: () => void } = $props();
</script>

<button type="button" class="button" aria-label={label} title={label} {onclick}>
	<Icon size={16} />
</button>

<style>
	.button {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 28px;
		height: 28px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	.button:hover {
		background: var(--hover);
		color: var(--text-secondary);
	}
</style>
