<script lang="ts">
	let { color, label }: { color: string; label?: string } = $props();
</script>

<span class="dot" style:background={color} title={label}></span>

<style>
	.dot {
		flex: none;
		width: 7px;
		height: 7px;
		border-radius: 50%;
	}
</style>
