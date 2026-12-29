<script lang="ts">
	let { width = "100%", height = 12, radius = 5 }: { width?: string; height?: number; radius?: number } =
		$props();
</script>

<span class="bar" style:width style:height="{height}px" style:border-radius="{radius}px"></span>

<style>
	.bar {
		display: block;
		background: var(--hover);
		animation: pulse 1.4s ease-in-out infinite;
	}

	@keyframes pulse {
		50% {
			opacity: 0.4;
		}
	}
</style>
