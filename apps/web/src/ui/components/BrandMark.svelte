<script lang="ts">
	let { size = 40 }: { size?: number } = $props();
</script>

<span
	class="mark"
	style:width="{size}px"
	style:height="{size}px"
	style:border-radius="{Math.round(size * 0.28)}px"
	style:font-size="{Math.round(size * 0.52)}px"
	aria-hidden="true">C</span
>

<style>
	.mark {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		background: var(--accent);
		color: var(--on-accent);
		font-weight: 800;
	}
</style>
