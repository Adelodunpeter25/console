<script lang="ts">
	import { isRasterImage } from "$lib/shared/composer/previewable.ts";
	import { imageNumber, mentionKind } from "$lib/shared/composer/mentions.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { useMediaUrl } from "../utils/media-source.svelte.ts";
	import HoverCard from "./HoverCard.svelte";

	const MAX_LINES = 400;

	/**
	 * What to show over a chip: the picture for an `[Image N]` chip, a thumbnail for an image file, or the
	 * start of a text file or paste. `pictures` are the message's own attachments, as data addresses.
	 */
	let {
		path,
		anchor,
		pictures = [],
		text,
		onenter,
		onleave,
	}: {
		path: string;
		anchor: DOMRect;
		pictures?: readonly string[];
		/** Text the page already holds, such as a paste that has not finished uploading. */
		text?: string;
		onenter?: () => void;
		onleave?: () => void;
	} = $props();

	const chat = useChat();
	const number = $derived(imageNumber({ path, label: "" }));
	const picture = $derived(number === undefined ? undefined : pictures[number - 1]);
	const isImageFile = $derived(mentionKind(path) === "file" && isRasterImage(path));
	const file = useMediaUrl(() => chat?.client, () => path, () => "image");

	let body = $state<string | undefined>();
	let failed = $state(false);

	$effect(() => {
		body = undefined;
		failed = false;
		if (text !== undefined) {
			body = text;
			return;
		}
		if (number !== undefined || isImageFile) return;
		const fs = chat?.client.fs;
		if (!fs) {
			failed = true;
			return;
		}
		let stale = false;
		fs.text(path).then(
			(next) => {
				if (!stale) body = next;
			},
			() => {
				if (!stale) failed = true;
			},
		);
		return () => {
			stale = true;
		};
	});

	const lines = $derived(body?.split("\n") ?? []);
</script>

{#if picture || (isImageFile && (file.url || file.failed)) || (number === undefined && !isImageFile)}
	<HoverCard {anchor} {onenter} {onleave} width={picture || isImageFile ? undefined : 520}>
		{#if picture}
			<img class="picture" src={picture} alt="" />
		{:else if isImageFile}
			{#if file.url}<img class="picture" src={file.url} alt="" />{:else}<p class="note">Preview unavailable</p>{/if}
		{:else if failed}
			<p class="note">Preview unavailable</p>
		{:else if body === undefined}
			<p class="note">Loading…</p>
		{:else}
			<div class="text">
				{#each lines.slice(0, MAX_LINES) as line, index (index)}<div>{line || " "}</div>{/each}
				{#if lines.length > MAX_LINES}<div class="more">Showing the first {MAX_LINES} of {lines.length} lines</div>{/if}
			</div>
		{/if}
	</HoverCard>
{/if}

<style>
	.picture {
		display: block;
		max-width: 320px;
		max-height: 240px;
		margin: 4px;
		border-radius: 7px;
		object-fit: contain;
	}

	.note {
		margin: 0;
		padding: 6px 8px;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.text {
		max-height: 260px;
		overflow: auto;
		padding: 6px 8px;
		font-family: var(--font-mono);
		font-size: 12px;
		white-space: pre;
		color: var(--text);
		user-select: text;
	}

	.more {
		padding-top: 4px;
		color: var(--text-tertiary);
	}
</style>
