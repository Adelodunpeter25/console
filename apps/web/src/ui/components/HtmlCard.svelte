<script lang="ts">
	import { Globe } from "@lucide/svelte";
	import type { ToolResult } from "$lib/index.ts";
	import { baseName } from "$lib/shared/path.ts";
	import { useChat } from "../utils/chat-context.ts";
	import EmbedCard from "./EmbedCard.svelte";

	/** The page a `render` tool made. It opens by itself when it arrives in a live run, and starts folded in history. */
	let { html, live = false }: { html: NonNullable<ToolResult["html"]>; live?: boolean } = $props();

	const chat = useChat();

	// svelte-ignore state_referenced_locally
	let expanded = $state(live);
	let measured = $state<number>();
	let address = $state<string>();
	let failed = $state(false);
	let frame = $state<HTMLIFrameElement>();

	const title = $derived(html.title.trim() || baseName(html.path) || "HTML page");
	const height = $derived(measured ?? (html.height > 0 ? Math.min(Math.max(html.height, 80), 2000) : 420));
	const snapshot = $derived.by(() => {
		if (!html.snapshot) return undefined;
		return URL.createObjectURL(new Blob([html.snapshot as BlobPart], { type: "image/png" }));
	});

	$effect(() => {
		const url = snapshot;
		return () => url && URL.revokeObjectURL(url);
	});

	$effect(() => {
		if (!expanded || address || !chat) return;
		chat.client.fs.htmlUrl(html.path).then(
			(url) => (address = url),
			() => (failed = true),
		);
	});

	// The page reports its height as a JSON-RPC message from inside the frame.
	$effect(() => {
		const onMessage = (event: MessageEvent) => {
			if (event.source !== frame?.contentWindow) return;
			const message = event.data;
			if (message?.method === "console/size-changed" && typeof message.params?.height === "number") {
				measured = Math.min(Math.max(message.params.height, 80), 4000);
			}
			if (message?.method === "console/open-link" && /^https?:\/\//.test(message.params?.url ?? "")) {
				window.open(message.params.url, "_blank", "noopener");
			}
		};
		window.addEventListener("message", onMessage);
		return () => window.removeEventListener("message", onMessage);
	});

	async function openInBrowser() {
		if (chat) window.open(await chat.client.fs.htmlUrl(html.path), "_blank", "noopener");
	}
</script>

<EmbedCard icon={Globe} {title}>
	{#snippet actions()}
		<button type="button" onclick={() => (expanded = !expanded)}>{expanded ? "Collapse" : "Expand"}</button>
		<button type="button" onclick={openInBrowser}>Open in browser</button>
	{/snippet}
	{#if !expanded}
		{#if snapshot}
			<button type="button" class="snapshot" aria-label="Expand {title}" onclick={() => (expanded = true)}><img src={snapshot} alt={title} /></button>
		{:else}
			<p class="note">HTML page · collapsed</p>
		{/if}
	{:else if failed}
		<p class="note">Page failed to load.</p>
	{:else if !address}
		<p class="note">Loading page…</p>
	{:else}
		<iframe bind:this={frame} src={address} title={title} sandbox="allow-scripts allow-forms allow-popups allow-downloads" style:height="{height}px"></iframe>
	{/if}
</EmbedCard>

<style>
	iframe {
		display: block;
		width: 100%;
		border: 0;
		background: transparent;
	}

	.snapshot {
		display: block;
		width: 100%;
		max-height: 280px;
		overflow: hidden;
		padding: 0;
		border: 0;
		background: transparent;
		cursor: pointer;
	}

	.snapshot img {
		display: block;
		width: 100%;
		object-fit: cover;
		object-position: top;
	}

	.note {
		margin: 0;
		padding: 12px;
		font-size: 12.5px;
		color: var(--text-tertiary);
	}
</style>
