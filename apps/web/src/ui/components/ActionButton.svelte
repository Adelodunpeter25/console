<script lang="ts">
	import type { Component } from "svelte";

	let {
		icon: Icon,
		label,
		onclick,
		active = false,
	}: { icon: Component<{ size?: number }>; label: string; onclick: () => void; active?: boolean } = $props();
</script>

<button type="button" class={["action", active && "active"]} aria-label={label} title={label} {onclick}>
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
		cursor: pointer;
	}

	.action:hover {
		background: rgba(240, 240, 240, 0.1);
		color: var(--text-secondary);
	}

	.active {
		color: var(--success);
	}
</style>
