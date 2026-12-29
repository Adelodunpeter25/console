<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { Snippet } from "svelte";

	let {
		label,
		status,
		icon,
		onremove,
	}: { label: string; status?: "uploading" | "failed"; icon?: Snippet; onremove?: () => void } = $props();
</script>

<span class={["chip", status]}>
	{#if status === "uploading"}<span class="spin"><Icon name="loader-circle" size={12} /></span>
	{:else if status === "failed"}<Icon name="triangle-alert" size={12} />
	{:else}{@render icon?.()}{/if}
	<span class="label">{label}</span>
	{#if onremove}
		<button type="button" aria-label="Remove {label}" onclick={onremove}><Icon name="x" size={10} /></button>
	{/if}
</span>

<style>
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		max-width: 260px;
		padding: 3px 4px 3px 8px;
		border: 1px solid var(--border);
		border-radius: 12px;
		background: var(--hover);
		font-size: 11.5px;
		color: var(--text-secondary);
	}

	.failed {
		color: var(--danger);
	}

	.label {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	button {
		display: flex;
		padding: 3px;
		border: 0;
		border-radius: 50%;
		background: transparent;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	button:hover {
		background: var(--overlay-strong);
	}

	.spin {
		display: flex;
		animation: spin 1s linear infinite;
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
