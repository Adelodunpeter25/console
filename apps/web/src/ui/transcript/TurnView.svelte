<script lang="ts">
	import { Copy, CornerDownRight, GitFork } from "@lucide/svelte";
	import type { TurnView } from "$lib/index.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { copyText, quoted } from "../utils/clipboard.ts";
	import { parseVisual } from "../utils/visual.ts";
	import ContextMenu, { type MenuEntry } from "../components/ContextMenu.svelte";
	import FileChip from "../components/FileChip.svelte";
	import Markdown from "../components/Markdown.svelte";
	import MediaBlock from "../components/MediaBlock.svelte";
	import MessageActions from "../components/MessageActions.svelte";
	import UserBubble from "../components/UserBubble.svelte";
	import RunActivity from "./RunActivity.svelte";

	let {
		turn,
		last,
		onexpandcall,
		onpreview,
	}: {
		turn: TurnView;
		last: boolean;
		onexpandcall?: (callId: string) => void;
		onpreview?: (url: string) => void;
	} = $props();

	const CHIPS_FOLDED = 3;

	const chat = useChat();

	let showAllChips = $state(false);

	/** Text a reader sees in each reply, with what the visuals of its tool calls show. */
	const replies = $derived(
		turn.responses.map((response) => ({
			id: response.id,
			createdAt: response.createdAt,
			tokPerSec: response.tokPerSec,
			texts: response.parts.flatMap((part) => (part.type === "text" && part.text.trim() ? [part.text] : [])),
		})).filter((reply) => reply.texts.length),
	);
	const liveText = $derived(
		turn.live.flatMap((part) => (part.type === "text" && part.text.trim() ? [part.text] : [])),
	);
	const visuals = $derived(
		(turn.run?.events ?? []).flatMap((event) => {
			if (event.type !== "toolCall" || !event.result?.visual) return [];
			const visual = parseVisual(event.result.visual.spec);
			return visual ? [{ id: event.id, visual }] : [];
		}),
	);
	const working = $derived(last && turn.run?.status === "working");
	const showing = $derived(
		showAllChips || turn.changes.length <= CHIPS_FOLDED + 1 ? turn.changes.length : CHIPS_FOLDED,
	);
	const folded = $derived(turn.changes.length - showing);

	const replyMenu = (text: string): MenuEntry[] => {
		const picked = getSelection()?.toString() ?? "";
		const entries: MenuEntry[] = [];
		if (picked.trim()) {
			entries.push({ label: "Copy", icon: Copy, shortcut: "Mod+C", onselect: () => void copyText(picked) });
			if (chat?.cite) entries.push({ label: "Reply", icon: CornerDownRight, onselect: () => chat.cite?.(quoted(picked)) });
			entries.push("separator");
		}
		entries.push({ label: "Copy message", icon: Copy, onselect: () => void copyText(text) });
		if (chat?.cite) entries.push({ label: "Reply to message", icon: CornerDownRight, onselect: () => chat.cite?.(quoted(text)) });
		return entries;
	};
	const userMenu = (text: string): MenuEntry[] => [
		{ label: "Copy message", icon: Copy, onselect: () => void copyText(text) },
		...(chat?.cite ? [{ label: "Reply to message", icon: CornerDownRight, onselect: () => chat.cite?.(quoted(text)) }] : []),
	];
</script>

<section class="turn">
	{#if turn.user}
		<ContextMenu items={() => userMenu(turn.user?.content ?? "")}>
			<UserBubble message={turn.user} {onpreview} />
		</ContextMenu>
	{:else if turn.wakeLabel}
		<p class="wake">{turn.wakeLabel}</p>
	{/if}

	{#if turn.run}
		<RunActivity run={turn.run} live={working} {onexpandcall} />
	{/if}

	{#each visuals as { id, visual } (id)}
		<MediaBlock {visual} {onpreview} />
	{/each}

	{#each replies as reply, index (reply.id ?? index)}
		<ContextMenu items={() => replyMenu(reply.texts.join("\n\n"))}>
			<div class="reply">
				{#each reply.texts as text, at (at)}
					<Markdown {text} />
				{/each}
			</div>
		</ContextMenu>
		{#if index === replies.length - 1 && !working}
			<MessageActions text={replies.flatMap((r) => r.texts).join("\n\n")} messageId={reply.id} createdAt={reply.createdAt} tokPerSec={reply.tokPerSec} />
		{/if}
	{/each}
	{#each liveText as text, index (index)}
		<Markdown {text} streaming />
	{/each}

	{#if turn.changes.length}
		<div class="changes">
			{#each turn.changes.slice(0, showing) as change (change.path)}
				<FileChip {change} />
			{/each}
			{#if folded > 0}
				<button type="button" class="fold" onclick={() => (showAllChips = true)}>+{folded} more</button>
			{:else if showAllChips && turn.changes.length > CHIPS_FOLDED + 1}
				<button type="button" class="fold" onclick={() => (showAllChips = false)}>Show less</button>
			{/if}
		</div>
	{/if}
</section>

<style>
	.turn {
		display: flex;
		flex-direction: column;
		gap: 14px;
	}

	.reply {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}

	.wake {
		margin: 0;
		font-size: 12px;
		color: var(--text-tertiary);
		text-align: center;
	}

	.changes {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
	}

	.fold {
		padding: 4px 9px;
		border: 1px solid var(--border);
		border-radius: 7px;
		background: transparent;
		font-size: 12px;
		color: var(--text-tertiary);
		cursor: pointer;
	}
</style>
