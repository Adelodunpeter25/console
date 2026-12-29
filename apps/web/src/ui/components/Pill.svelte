<script lang="ts">
	import type { Snippet } from "svelte";

	/** The floating row's pill: 31px, fully rounded, on the raised color. */
	let {
		children,
		title,
		onclick,
		...rest
	}: { children: Snippet; title?: string; onclick?: () => void; [key: string]: unknown } = $props();
</script>

<button type="button" class="pill" {title} {onclick} {...rest}>{@render children()}</button>

<style>
	.pill {
		display: flex;
		flex: none;
		align-items: center;
		gap: 6px;
		height: 31px;
		padding: 0 10px;
		border: 0;
		border-radius: 999px;
		background: var(--raised);
		color: var(--text-secondary);
		font-size: 12px;
		font-weight: 500;
		cursor: pointer;
	}

	.pill:hover {
		background: color-mix(in srgb, var(--raised), rgba(225, 228, 232, 0.09));
	}
</style>
