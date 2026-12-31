<script lang="ts">
	import type { TurnView } from "$lib/index.ts";
	import FileChip from "../components/FileChip.svelte";
	import Markdown from "../components/Markdown.svelte";
	import HtmlCard from "../components/HtmlCard.svelte";
	import McpAppCard from "../components/McpAppCard.svelte";
	import MediaBlock from "../components/MediaBlock.svelte";
	import MessageActions from "../components/MessageActions.svelte";
	import UserBubble from "../components/UserBubble.svelte";
	import { parseVisual } from "../utils/visual.ts";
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

	let showAllChips = $state(false);

	const texts = $derived(
		turn.responses.flatMap(({ parts }) =>
			parts.flatMap((part) => (part.type === "text" && part.text.trim() ? [part.text] : [])),
		),
	);
	const finalReply = $derived(turn.responses.findLast((response) => response.parts.some((part) => part.type === "text")));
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
	const embeds = $derived.by(() => {
		// One card per artifact: an update re-renders the same page.
		const shown = new Set<string>();
		return (turn.run?.events ?? []).flatMap((event) => {
			if (event.type !== "toolCall") return [];
			const html = event.result?.html;
			if (html) return shown.has(html.path) ? [] : (shown.add(html.path), [event]);
			return event.result?.mcpApp ? [event] : [];
		});
	});
	const working = $derived(last && turn.run?.status === "working");
	const showing = $derived(
		showAllChips || turn.changes.length <= CHIPS_FOLDED + 1 ? turn.changes.length : CHIPS_FOLDED,
	);
	const folded = $derived(turn.changes.length - showing);
</script>

<section class="turn" data-prompt-id={turn.user?.id}>
	{#if turn.user}
		<UserBubble message={turn.user} {onpreview} />
	{:else if turn.wakeLabel}
		<p class="wake">{turn.wakeLabel}</p>
	{/if}

	{#if turn.run}
		<RunActivity run={turn.run} live={working} {onexpandcall} />
	{/if}

	{#each visuals as { id, visual } (id)}
		<MediaBlock {visual} {onpreview} />
	{/each}

	{#each embeds as event (event.id)}
		{#if event.result?.html}
			<HtmlCard html={event.result.html} live={working} />
		{:else if event.result?.mcpApp}
			<McpAppCard app={event.result.mcpApp} call={event.call} messageId={event.result.resultMessageId} live={working} />
		{/if}
	{/each}

	{#if texts.length || liveText.length}
		<div class="reply message">
			{#each texts as text, index (index)}
				<Markdown {text} />
			{/each}
			{#each liveText as text, index (index)}
				<Markdown {text} streaming />
			{/each}

			{#if !working}
				<div class="footer">
					{#if turn.changes.length}
						<div class="changes">
							{#each turn.changes.slice(0, showing) as change (change.path + ":" + change.turnIndex)}
								<FileChip {change} />
							{/each}
							{#if folded > 0}
								<button type="button" class="fold" onclick={() => (showAllChips = true)}>+{folded} more</button>
							{:else if showAllChips && turn.changes.length > CHIPS_FOLDED + 1}
								<button type="button" class="fold" onclick={() => (showAllChips = false)}>Show less</button>
							{/if}
						</div>
					{/if}
					<MessageActions
						text={texts.join("\n\n")}
						messageId={finalReply?.id}
						createdAt={finalReply?.createdAt}
						tokPerSec={finalReply?.tokPerSec}
					/>
				</div>
			{/if}
		</div>
	{/if}
</section>

<style>
	.turn {
		display: flex;
		flex-direction: column;
		gap: 14px;
		/* A sent message arrives with a small rise, as the desktop plays it. */
		animation: arrive 200ms ease-out;
		}

		@keyframes arrive {
		from {
			opacity: 0;
			transform: translateY(9px);
		}
		}

	.reply {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.footer {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.wake {
		margin: 0;
		padding: 5px 10px;
		font-size: 11.5px;
		color: var(--text-tertiary);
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
		cursor: default;
	}
</style>
