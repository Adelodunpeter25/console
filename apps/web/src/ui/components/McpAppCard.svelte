<script lang="ts">
	import { Package } from "@lucide/svelte";
	import type { ToolCall, ToolResult } from "$lib/index.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { newNonce, withBridge } from "../utils/mcp-bridge.ts";
	import EmbedCard from "./EmbedCard.svelte";

	/** An interactive view an MCP server declared for a tool; the server builds the page that frames it. */
	let {
		app,
		call,
		messageId,
		live = false,
	}: { app: NonNullable<ToolResult["mcpApp"]>; call: ToolCall; messageId?: string; live?: boolean } = $props();

	const chat = useChat();
	const nonce = newNonce();

	// svelte-ignore state_referenced_locally
	let expanded = $state(live);
	let page = $state<string>();
	let error = $state<string>();
	let measured = $state<number>();
	let frame = $state<HTMLIFrameElement>();

	$effect(() => {
		if (!expanded || page || error || !chat) return;
		const controller = new AbortController();
		chat.client.mcp
			.appView(
				{ ...app, nonce, sessionId: chat.sessionId, messageId, callId: call.id },
				controller.signal,
			)
			.then(
				(html) => (page = withBridge(html)),
				(failure) => {
					if (!controller.signal.aborted) error = failure instanceof Error ? failure.message : "The app view did not load.";
				},
			);
		return () => controller.abort();
	});

	// The page speaks to its host through the bridge; each message carries the nonce the view cannot read.
	$effect(() => {
		const onMessage = async (event: MessageEvent) => {
			if (event.source !== frame?.contentWindow || typeof event.data?.consoleMcp !== "string") return;
			let message: { nonce?: string; kind?: string; height?: number; url?: string; id?: number; method?: string; params?: unknown };
			try {
				message = JSON.parse(event.data.consoleMcp);
			} catch {
				return;
			}
			if (message.nonce !== nonce) return;
			if (message.kind === "size" && typeof message.height === "number") {
				measured = Math.min(Math.max(message.height, 40), 640);
			} else if (message.kind === "open-link" && /^https?:\/\//.test(message.url ?? "")) {
				window.open(message.url, "_blank", "noopener");
			} else if (message.kind === "rpc" && typeof message.id === "number" && chat) {
				const reply = (ok: boolean, payload: unknown) =>
					frame?.contentWindow?.postMessage({ consoleMcpRespond: { id: message.id, ok, payload } }, "*");
				try {
					reply(true, await chat.client.mcp.appRpc(app.serverId, message.method ?? "", message.params));
				} catch (failure) {
					reply(false, failure instanceof Error ? failure.message : "Request failed");
				}
			}
		};
		window.addEventListener("message", onMessage);
		return () => window.removeEventListener("message", onMessage);
	});
</script>

<EmbedCard icon={Package} title="{app.tool} app" subtitle={app.serverId}>
	{#snippet actions()}
		<button type="button" onclick={() => { expanded = !expanded; if (expanded) error = undefined; }}>{expanded ? "Collapse" : "Expand"}</button>
	{/snippet}
	{#if !expanded}
		<p class="note">Interactive view · collapsed</p>
	{:else if error}
		<p class="note">The app view could not load: {error}</p>
	{:else if !page}
		<p class="note">Loading app…</p>
	{:else}
		<iframe bind:this={frame} srcdoc={page} title="{app.tool} app" sandbox="allow-scripts" style:height="{measured ?? 360}px"></iframe>
	{/if}
</EmbedCard>

<style>
	iframe {
		display: block;
		width: 100%;
		border: 0;
		background: transparent;
	}

	.note {
		margin: 0;
		padding: 12px;
		font-size: 12.5px;
		color: var(--text-tertiary);
	}
</style>
