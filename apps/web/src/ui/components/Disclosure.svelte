<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { Snippet } from "svelte";

	/**
	 * A row that folds its body. With a `glyph` the chevron takes the glyph's place while the pointer is
	 * over the row, as on the desktop; without one it sits after the text.
	 */
	let {
		open = $bindable(false),
		glyph,
		glyphSize = 13,
		header,
		children,
	}: { open?: boolean; glyph?: Snippet; glyphSize?: number; header: Snippet; children: Snippet } = $props();
</script>

<div class="disclosure">
	<button type="button" class="toggle" aria-expanded={open} onclick={() => (open = !open)}>
		{#if glyph}
			<span class="swap" style:width="{glyphSize}px" style:height="{glyphSize}px">
				<span class="shown">{@render glyph()}</span>
				<span class="chevron">{#if open}<Icon name="chevron-up" size={glyphSize} />{:else}<Icon name="chevron-right" size={glyphSize} />{/if}</span>
			</span>
		{/if}
		{@render header()}
		{#if !glyph}
			<span class="after">{#if open}<Icon name="chevron-up" size={12} />{:else}<Icon name="chevron-right" size={12} />{/if}</span>
		{/if}
	</button>
	{#if open}
		<div class="body">{@render children()}</div>
	{/if}
</div>

<style>
	.toggle {
		display: flex;
		align-items: center;
		gap: 8px;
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

	.swap {
		position: relative;
		flex: none;
	}

	.shown,
	.chevron {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		justify-content: center;
	}

	.chevron {
		opacity: 0;
		color: var(--text-tertiary);
	}

	.toggle:hover .shown {
		opacity: 0;
	}

	.toggle:hover .chevron {
		opacity: 1;
	}

	.after {
		display: flex;
		color: var(--text-ghost);
	}

	.body {
		margin-top: 0;
	}
</style>
