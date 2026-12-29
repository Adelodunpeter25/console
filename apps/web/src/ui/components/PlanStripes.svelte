<script lang="ts">
	/**
	 * Plan mode, as faint slanted lines over the whole surface. Put it first in a card that is
	 * `position: relative; isolation: isolate`, so everything else paints above it.
	 */
	let { radius }: { radius: number } = $props();
</script>

<span class="stripes" style:border-radius="{radius}px" aria-hidden="true"></span>

<style>
	.stripes {
		position: absolute;
		inset: 0;
		z-index: -1;
		pointer-events: none;
		background: repeating-linear-gradient(135deg, rgba(226, 121, 91, 0.24) 0 1px, transparent 1px 6px);
	}
</style>
