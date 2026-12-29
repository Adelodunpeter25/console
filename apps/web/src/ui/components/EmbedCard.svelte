<script lang="ts">
	import type { Snippet } from "svelte";
	import Icon from "./Icon.svelte";

	/** The frame of an inline card: an icon and a title, actions on the right, and a body below. */
	let {
		icon,
		title,
		subtitle,
		actions,
		children,
	}: {
		icon: string;
		title: string;
		subtitle?: string;
		actions?: Snippet;
		children: Snippet;
	} = $props();
</script>

<div class="card">
	<div class="header">
		<span class="who"><span class="icon"><Icon name={icon} size={15} /></span><span class="title">{title}</span>{#if subtitle}<span class="subtitle">{subtitle}</span>{/if}</span>
		<span class="actions">{@render actions?.()}</span>
	</div>
	{@render children()}
</div>

<style>
	.card {
		overflow: hidden;
		margin: 6px 0;
		border: 1px solid var(--border);
		border-radius: 10px;
		background: var(--surface);
	}

	.header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding: 9px 12px;
		border-bottom: 1px solid var(--border);
	}

	.who {
		display: flex;
		align-items: center;
		flex: 1;
		gap: 8px;
		min-width: 0;
	}

	.icon {
		display: flex;
		color: var(--accent);
	}

	.title {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 13px;
		font-weight: 600;
	}

	.subtitle {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.actions {
		display: flex;
		align-items: center;
		gap: 6px;
	}

	.actions :global(button) {
		padding: 4px 8px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		font-size: 11.5px;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.actions :global(button:hover) {
		background: var(--hover);
	}
</style>
