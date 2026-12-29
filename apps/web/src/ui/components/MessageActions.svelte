<script lang="ts">
	import { GitFork } from "@lucide/svelte";
	import { formatMessageTime } from "$lib/shared/time.ts";
	import { useChat } from "../utils/chat-context.ts";
	import ActionButton from "./ActionButton.svelte";
	import CopyButton from "./CopyButton.svelte";

	let {
		text,
		messageId,
		createdAt,
		tokPerSec,
		align = "start",
	}: {
		text: string;
		messageId?: string;
		createdAt?: number;
		tokPerSec?: number;
		align?: "start" | "end";
	} = $props();

	const chat = useChat();

	const rate = $derived(tokPerSec && Number.isFinite(tokPerSec) && tokPerSec > 0 ? `${tokPerSec.toFixed(1)} tok/s` : undefined);
</script>

<!-- Hidden until the message under the pointer is hovered, like the desktop; the row keeps its height so nothing shifts. -->
<div class={["actions", align]}>
	{#if createdAt}<span class="meta">{formatMessageTime(createdAt)}</span>{/if}
	{#if rate}<span class="meta">{rate}</span>{/if}
	{#if messageId && chat?.fork}
		<ActionButton icon={GitFork} label="Fork from this message" onclick={() => chat.fork?.(messageId)} />
	{/if}
	<CopyButton {text} />
</div>

<style>
	.actions {
		display: flex;
		align-items: center;
		height: 27px;
		gap: 1px;
		visibility: hidden;
	}

	.end {
		justify-content: flex-end;
	}

	:global(.message:hover) .actions,
	.actions:focus-within {
		visibility: visible;
	}

	.meta {
		padding: 0 4px;
		font-size: 11.5px;
		color: var(--text-ghost);
	}
</style>
