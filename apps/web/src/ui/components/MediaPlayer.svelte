<script lang="ts">
	import { useChat } from "../utils/chat-context.ts";
	import { useMediaUrl } from "../utils/media-source.svelte.ts";

	let { kind, path, label }: { kind: "video" | "audio"; path: string; label?: string } = $props();

	const chat = useChat();
	const source = useMediaUrl(
		() => chat?.client,
		() => path,
		() => "media",
	);
</script>

<div class="player">
	{#if source.failed}
		<p class="note">Could not load {label ?? path}.</p>
	{:else if !source.url}
		<span class="placeholder" aria-hidden="true"></span>
	{:else if kind === "video"}
		<!-- svelte-ignore a11y_media_has_caption -->
		<video src={source.url} controls preload="metadata"></video>
	{:else}
		<audio src={source.url} controls preload="metadata"></audio>
	{/if}
</div>

<style>
	.player {
		display: flex;
		justify-content: center;
		width: 100%;
	}

	video {
		display: block;
		max-width: 100%;
		max-height: 420px;
		border: 1px solid var(--border);
		border-radius: 10px;
		background: #000;
	}

	audio {
		width: min(420px, 100%);
		color-scheme: dark;
	}

	.note {
		margin: 0;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.placeholder {
		display: block;
		width: 320px;
		height: 54px;
		border-radius: 10px;
		background: var(--raised);
	}
</style>
