<script lang="ts">
	import { ChevronDown } from "@lucide/svelte";

	let {
		label,
		count,
		collapsed,
		ontoggle,
	}: { label: string; count: number; collapsed: boolean; ontoggle: () => void } = $props();
</script>

<button type="button" class="header" aria-expanded={!collapsed} onclick={ontoggle}>
	<span class={["chevron", collapsed && "folded"]}><ChevronDown size={12} /></span>
	<span class="label">{label}</span>
	<span class="count">{count}</span>
</button>

<style>
	.header {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		height: 32px;
		margin-top: 4px;
		padding: 0 8px;
		border: 0;
		border-radius: 8px;
		background: transparent;
		text-align: left;
		cursor: default;
	}

	.header:hover {
		background: var(--hover);
	}

	.chevron {
		display: flex;
		color: var(--text-ghost);
	}

	.folded {
		transform: rotate(-90deg);
	}

	.label {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 14.5px;
		font-weight: 600;
		color: var(--text-secondary);
	}

	.count {
		flex: none;
		padding-bottom: 2px;
		font-size: 12px;
		color: var(--text-ghost);
	}
</style>
