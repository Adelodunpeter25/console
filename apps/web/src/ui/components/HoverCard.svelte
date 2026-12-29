<script lang="ts">
	import type { Snippet } from "svelte";

	/** A card that floats above a rect, left edges aligned, kept inside the window, as the desktop's chip cards do. */
	let {
		anchor,
		children,
		onenter,
		onleave,
		width,
	}: { anchor: DOMRect; children: Snippet; onenter?: () => void; onleave?: () => void; width?: number } = $props();

	// Placed against the window, whatever transformed box (the composer's scrolling mirror) it is written in.
	// Measured as its content settles, so it can sit above the anchor by its real height.
	const place = (node: HTMLElement) => {
		document.body.append(node);
		const set = () => {
			const box = node.getBoundingClientRect();
			node.style.top = `${Math.max(8, anchor.top - 6 - box.height)}px`;
			node.style.left = `${Math.min(Math.max(8, anchor.left), window.innerWidth - box.width - 8)}px`;
		};
		set();
		const watch = new ResizeObserver(set);
		watch.observe(node);
		return () => {
			watch.disconnect();
			node.remove();
		};
	};
</script>

<div class="card" {@attach place} style:width={width ? `${width}px` : undefined} role="tooltip" onpointerenter={onenter} onpointerleave={onleave}>
	{@render children()}
</div>

<style>
	.card {
		position: fixed;
		top: 0;
		left: 0;
		z-index: 100;
		border: 1px solid var(--border-strong);
		border-radius: 10px;
		background: var(--raised);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
		overflow: hidden;
	}
</style>
