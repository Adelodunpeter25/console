<script lang="ts">
	import type { Component } from "svelte";

	let {
		icon: Icon,
		label,
		onclick,
	}: { icon: Component<{ size?: number }>; label: string; onclick: () => void } = $props();
</script>

<button type="button" class="action" aria-label={label} title={label} {onclick}>
	<Icon size={14} />
</button>

<style>
	.action {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 27px;
		height: 27px;
		padding: 0;
		border: 0;
		border-radius: 8px;
		background: transparent;
		color: var(--text-ghost);
		cursor: default;
	}

	.action:hover {
		background: var(--overlay-strong);
	}
</style>
