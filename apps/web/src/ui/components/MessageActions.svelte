<script lang="ts">
	import { Check, Copy, GitFork } from "@lucide/svelte";
	import { formatMessageTime } from "$lib/shared/time.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { copyText } from "../utils/clipboard.ts";
	import ActionButton from "./ActionButton.svelte";

	let {
		text,
		messageId,
		createdAt,
		tokPerSec,
	}: { text: string; messageId?: string; createdAt?: number; tokPerSec?: number } = $props();

	const chat = useChat();

	let copied = $state(false);

	async function copy() {
		copied = await copyText(text);
		setTimeout(() => (copied = false), 1500);
	}
</script>

<div class="actions">
	{#if createdAt}<span class="meta">{formatMessageTime(createdAt)}</span>{/if}
	{#if tokPerSec}<span class="meta">{tokPerSec.toFixed(1)} tok/s</span>{/if}
	{#if messageId && chat?.fork}
		<ActionButton icon={GitFork} label="Fork from this message" onclick={() => chat.fork?.(messageId)} />
	{/if}
	<ActionButton icon={copied ? Check : Copy} label={copied ? "Copied" : "Copy"} active={copied} onclick={copy} />
</div>

<style>
	.actions {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 2px;
		margin-top: -6px;
	}

	.meta {
		padding: 0 4px;
		font-size: 11.5px;
		color: var(--text-ghost);
	}
</style>
