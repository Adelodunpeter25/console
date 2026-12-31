<script lang="ts">
	import Icon from "./Icon.svelte";

	let {
		label,
		count,
		collapsed,
		ontoggle,
		onadd,
		dim = false,
	}: {
		label: string;
		count: number;
		collapsed: boolean;
		ontoggle: () => void;
		/** A project header starts a chat in that project. */
		onadd?: () => void;
		dim?: boolean;
	} = $props();
</script>

<div class={["header", dim && "dim"]}>
	<button type="button" class="toggle" aria-expanded={!collapsed} onclick={ontoggle}>
		<span class={["chevron", collapsed && "folded"]}><Icon name="chevron-down" size={12} /></span>
		<span class="label">{label}</span>
		<span class="count">{count}</span>
	</button>
	{#if onadd}
		<button type="button" class="add" aria-label="New chat" title="New chat" onclick={onadd}><Icon name="plus" size={14} /></button>
	{/if}
</div>

<style>
	.header {
		display: flex;
		align-items: center;
		width: 100%;
		height: 32px;
		margin-top: 4px;
		margin-bottom: 4px;
		padding-right: 8px;
		border-radius: 8px;
	}

	.header:hover {
		background: var(--hover);
	}

	.dim {
		opacity: 0.7;
	}

	.toggle {
		display: flex;
		align-items: center;
		flex: 1;
		gap: 10px;
		min-width: 0;
		height: 100%;
		padding: 0 0 0 8px;
		border: 0;
		background: transparent;
		text-align: left;
		cursor: default;
	}

	.add {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 20px;
		height: 20px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-secondary);
		cursor: default;
	}

	.add:hover {
		background: var(--overlay-strong);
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
