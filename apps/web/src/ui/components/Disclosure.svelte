<script lang="ts">
	import { ChevronRight, ChevronUp } from "@lucide/svelte";
	import type { Snippet } from "svelte";

	/** A row that folds its body. The chevron follows the header text, and turns up while open, as on the desktop. */
	let {
		open = $bindable(false),
		header,
		children,
	}: { open?: boolean; header: Snippet; children: Snippet } = $props();
</script>

<div class="disclosure">
	<button type="button" class="toggle" aria-expanded={open} onclick={() => (open = !open)}>
		{@render header()}
		<span class="chevron">{#if open}<ChevronUp size={12} />{:else}<ChevronRight size={12} />{/if}</span>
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
		padding: 5px 2px;
		border: 1px solid transparent;
		border-radius: 6px;
		background: transparent;
		text-align: left;
		font-size: 11.5px;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	.chevron {
		display: flex;
		color: var(--text-ghost);
	}

	.body {
		margin-top: 0;
	}
</style>
