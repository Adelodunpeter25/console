<script lang="ts">
	import Icon from "./Icon.svelte";
	import { useChat } from "../utils/chat-context.ts";
	import { useMediaUrl } from "../utils/media-source.svelte.ts";

	let { path, alt = "", onpreview }: { path: string; alt?: string; onpreview?: (url: string) => void } = $props();

	const chat = useChat();
	const source = useMediaUrl(
		() => chat?.client,
		() => path,
		() => "image",
	);
</script>

{#if source.failed}
	<span class="missing"><Icon name="gallery" size={14} /> {alt || "Image unavailable"}</span>
{:else if source.url}
	<button type="button" class="image" onclick={() => source.url && onpreview?.(source.url)}>
		<img src={source.url} {alt} loading="lazy" />
	</button>
{:else}
	<span class="placeholder" aria-hidden="true"></span>
{/if}

<style>
	.image {
		display: block;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: 10px;
		background: var(--inset);
		overflow: hidden;
		cursor: zoom-in;
		max-width: 100%;
	}

	img {
		display: block;
		max-width: 100%;
		max-height: 420px;
		object-fit: contain;
	}

	.missing {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 8px 10px;
		border: 1px dashed var(--border);
		border-radius: 8px;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.placeholder {
		display: block;
		width: 240px;
		height: 140px;
		border-radius: 10px;
		background: var(--raised);
	}
</style>
