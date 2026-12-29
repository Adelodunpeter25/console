<script lang="ts">
	import { ChevronRight } from "@lucide/svelte";
	import type { Snippet } from "svelte";

	let {
		open = $bindable(false),
		header,
		children,
	}: { open?: boolean; header: Snippet; children: Snippet } = $props();
</script>

<div class="disclosure">
	<button type="button" class="toggle" aria-expanded={open} onclick={() => (open = !open)}>
		<span class={["chevron", open && "open"]}><ChevronRight size={12} /></span>
		{@render header()}
	</button>
	{#if open}
		<div class="body">{@render children()}</div>
	{/if}
</div>

<style>
	.toggle {
		display: flex;
		align-items: center;
		gap: 7px;
		width: 100%;
		padding: 2px 0;
		border: 0;
		background: transparent;
		text-align: left;
		color: var(--text-tertiary);
		font-size: 12px;
		cursor: pointer;
	}

	.toggle:hover {
		color: var(--text-secondary);
	}

	.chevron {
		display: flex;
		color: var(--text-ghost);
		transition: transform 0.12s;
	}

	.open {
		transform: rotate(90deg);
	}

	.body {
		margin-top: 6px;
	}
</style>
