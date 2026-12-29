<script lang="ts">
	import Icon from "./Icon.svelte";

	let { src, onclose }: { src: string; onclose: () => void } = $props();
</script>

<svelte:window onkeydown={(event) => event.key === "Escape" && onclose()} />

<div class="backdrop" role="dialog" aria-modal="true" aria-label="Image preview" tabindex="-1" onclick={onclose} onkeydown={() => {}}>
	<img {src} alt="Preview" />
	<button type="button" class="close" aria-label="Close" onclick={onclose}><Icon name="x" size={18} /></button>
</div>

<style>
	.backdrop {
		position: fixed;
		inset: 0;
		z-index: 60;
		display: flex;
		align-items: center;
		justify-content: center;
		background: rgba(0, 0, 0, 0.82);
		cursor: zoom-out;
	}

	img {
		max-width: 92vw;
		max-height: 92vh;
		object-fit: contain;
	}

	.close {
		position: absolute;
		top: 16px;
		right: 16px;
		display: flex;
		padding: 8px;
		border: 0;
		border-radius: 8px;
		background: rgba(255, 255, 255, 0.1);
		color: var(--text);
		cursor: pointer;
	}
</style>
