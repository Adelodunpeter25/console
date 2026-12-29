<script lang="ts">
	import Icon from "./Icon.svelte";
	import { DropdownMenu } from "bits-ui";
	import { baseName } from "$lib/shared/path.ts";
	import type { ChatContext } from "../utils/chat-context.ts";
	import { mediaKindOf } from "../utils/file-icons.ts";

	/** Opens at the pointer when a file reference in the transcript is right-clicked. */
	let {
		chat,
		path,
		x,
		y,
		onclose,
	}: { chat: ChatContext; path: string; x: number; y: number; onclose: () => void } = $props();

	const isHtml = $derived(/\.html?$/i.test(path));
	const point = $derived({ getBoundingClientRect: () => new DOMRect(x, y, 0, 0) });

	async function save() {
		const bytes = await chat.client.fs.download(path);
		const url = URL.createObjectURL(new Blob([bytes as BlobPart]));
		const link = Object.assign(document.createElement("a"), { href: url, download: baseName(path) });
		document.body.append(link);
		link.click();
		link.remove();
		setTimeout(() => URL.revokeObjectURL(url), 10_000);
	}

	async function show(address: Promise<string>) {
		window.open(await address, "_blank", "noopener");
	}
</script>

<DropdownMenu.Root open onOpenChange={(open) => !open && onclose()}>
	<DropdownMenu.Portal>
		<DropdownMenu.Content class="menu" customAnchor={point} side="bottom" align="start" collisionPadding={8}>
			{#if isHtml}
				<DropdownMenu.Item class="item" onSelect={() => show(chat.client.fs.htmlUrl(path))}>
					<span class="glyph"><Icon name="globe" size={14} /></span><span class="label">Open in browser</span>
				</DropdownMenu.Item>
			{:else}
				<DropdownMenu.Item class="item" disabled={!mediaKindOf(path)} onSelect={() => show(chat.client.fs.mediaUrl(path))}>
					<span class="glyph"><Icon name="open-file" size={14} /></span><span class="label">Open</span>
				</DropdownMenu.Item>
			{/if}
			<DropdownMenu.Separator class="separator" />
			<DropdownMenu.Item class="item" onSelect={save}>
				<span class="glyph"><Icon name="download" size={14} /></span><span class="label">Download</span>
			</DropdownMenu.Item>
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>
