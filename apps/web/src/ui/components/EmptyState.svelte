<script lang="ts">
	import type { Snippet } from "svelte";

	let { title, hint, children }: { title: string; hint?: string; children?: Snippet } = $props();
</script>

<div class="empty">
	<h2>{title}</h2>
	{#if hint}<p>{hint}</p>{/if}
	{@render children?.()}
</div>

<style>
	.empty {
		display: flex;
		flex: 1;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 8px;
		padding: 24px;
		text-align: center;
	}

	h2 {
		margin: 0;
		font-size: 15px;
		font-weight: 600;
	}

	p {
		max-width: 360px;
		margin: 0;
		font-size: 12.5px;
		line-height: 1.5;
		color: var(--text-tertiary);
	}
</style>
