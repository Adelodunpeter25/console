<script lang="ts">
	import type { Visual } from "../utils/visual.ts";
	import InlineImage from "./InlineImage.svelte";
	import MediaPlayer from "./MediaPlayer.svelte";
	import PdfCard from "./PdfCard.svelte";

	let { visual, onpreview }: { visual: Visual; onpreview?: (url: string) => void } = $props();
</script>

<div class="media">
	{#if visual.title}<p class="title">{visual.title}</p>{/if}
	{#each visual.blocks as block, index (index)}
		{#if block.type === "image"}
			<InlineImage path={block.path} alt={block.alt} {onpreview} />
		{:else if block.kind === "pdf"}
			<PdfCard path={block.path} label={block.label} pages={block.pages} />
		{:else}
			<MediaPlayer kind={block.kind} path={block.path} label={block.label} />
		{/if}
	{/each}
</div>

<style>
	.media {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 8px;
	}

	.title {
		margin: 0;
		font-size: 12px;
		color: var(--text-tertiary);
	}
</style>
