<script lang="ts">
	import { type Snippet, tick } from "svelte";
	import type { ChatController, SessionPrompt } from "$lib/index.ts";
	import EmptyState from "../components/EmptyState.svelte";
	import Lightbox from "../components/Lightbox.svelte";
	import PromptJump from "../components/PromptJump.svelte";
	import SelectionBar from "../components/SelectionBar.svelte";
	import { type ScrollFollow, stickToBottom } from "../utils/stick-to-bottom.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import WorkingIndicator from "../components/WorkingIndicator.svelte";
	import TranscriptSkeleton from "./TranscriptSkeleton.svelte";
	import TurnView from "./TurnView.svelte";

	let { chat, pills }: { chat: ChatController; pills?: Snippet } = $props();

	const view = useReadable(() => chat.transcript);
	const transcript = $derived(view.current);
	const run = useReadable(() => chat.run);
	// The row at the end while a run goes, from the moment of sending: the model may take a while to answer.
	const working = $derived(run.current && run.current.status !== "idle" ? run.current : undefined);
	const toolCalls = $derived(
		(transcript?.turns.at(-1)?.run?.events ?? []).filter((event) => event.type === "toolCall").length,
	);

	let column = $state<HTMLElement>();
	let scroller = $state<HTMLElement>();
	const NEAR_TOP_PX = 240;
	let preview = $state<string>();
	let atBottom = $state(true);
	let follower: ScrollFollow | undefined;
	let prompts = $state.raw<SessionPrompt[]>([]);
	let hovered = $state(false);

	/** Older turns come in by themselves: near the top, or when what is loaded does not fill the view. */
	async function checkOlder() {
		const box = scroller;
		const now = transcript;
		if (!box || !now || !now.hasMore || now.loadingOlder || now.loading || !now.turns.length) return;
		const short = box.scrollHeight <= box.clientHeight + 1;
		// Following the end means the top is not where the reader is, even if it is near before the first scroll.
		if (!short && (follower?.atBottom || box.scrollTop > NEAR_TOP_PX)) return;
		const height = box.scrollHeight;
		const top = box.scrollTop;
		await chat.loadOlder();
		await tick();
		// Keep what was on screen where it was, however much came in above it.
		if (!short && !follower?.atBottom) box.scrollTop = top + (box.scrollHeight - height);
	}

	$effect(() => {
		if (transcript && !transcript.loading && !transcript.loadingOlder) void checkOlder();
	});

	async function loadPrompts() {
		try {
			prompts = await chat.prompts();
		} catch {
			// The list stays as it was; the popup keeps its last rows.
		}
	}

	function jump(promptId: string) {
		const target = document.querySelector(`[data-prompt-id="${CSS.escape(promptId)}"]`);
		target?.scrollIntoView({ behavior: "smooth", block: "start" });
	}
</script>

<div class="frame" role="presentation" onpointerenter={() => (hovered = true)} onpointerleave={() => (hovered = false)}>
<div class="scroll" bind:this={scroller} onscroll={checkOlder} {@attach stickToBottom((value) => (atBottom = value), (value) => (follower = value))}>
	<div class="column" bind:this={column}>
		{#if !transcript || transcript.loading}
			<TranscriptSkeleton />
		{:else if transcript.error && !transcript.turns.length}
			<EmptyState title="Could not open this chat" hint={transcript.error} />
		{:else}
			{#if transcript.loadingOlder}<p class="older">Loading earlier messages…</p>{/if}
			{#each transcript.turns as turn, index (turn.key)}
				<TurnView
					{turn}
					last={index === transcript.turns.length - 1}
					onexpandcall={(id) => chat.loadToolCall(id)}
					onpreview={(url) => (preview = url)}
				/>
			{:else}
				<EmptyState title="Nothing here yet" hint="Send a message to start this chat." />
			{/each}
			{#if working}
				<div class="working">
					<WorkingIndicator startedAt={working.startedAt} />
					{#if toolCalls}<span class="calls">· {toolCalls} {toolCalls === 1 ? "tool call" : "tool calls"}</span>{/if}
				</div>
			{/if}
		{/if}
	</div>
</div>

	<div class="overlay">
		<div class="overlay-column">
			<div class="pills">{@render pills?.()}</div>
			<PromptJump {prompts} {atBottom} visible={hovered} onrequest={loadPrompts} onjump={jump} ondown={() => follower?.follow()} />
		</div>
	</div>
</div>

<SelectionBar root={column} />
{#if preview}<Lightbox src={preview} onclose={() => (preview = undefined)} />{/if}

<style>
	.working {
		display: flex;
		align-items: center;
		gap: 7px;
		padding: 4px 2px;
	}

	.calls {
		font-size: 11.5px;
		color: var(--text-ghost);
	}

	.frame {
		position: relative;
		display: flex;
		flex: 1;
		min-height: 0;
	}

	.overlay {
		position: absolute;
		right: 0;
		bottom: 10px;
		left: 0;
		height: 31px;
		padding: 0 20px;
		pointer-events: none;
	}

	.overlay-column {
		position: relative;
		width: 768px;
		max-width: 100%;
		height: 31px;
		margin: 0 auto;
	}

	.pills {
		position: absolute;
		inset: 0;
		padding-right: 96px;
		pointer-events: auto;
	}

	.overlay-column :global(.zone),
	.overlay-column :global(.backdrop) {
		pointer-events: auto;
	}

	.scroll {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		/* The bottom clears the floating pill row (31px, 10px up), as the desktop's 44px does. */
		padding: 26px 24px 44px;
	}

	.column {
		display: flex;
		flex-direction: column;
		gap: 28px;
		width: 728px;
		max-width: 100%;
		margin: 0 auto;
		user-select: text;
		-webkit-user-select: text;
	}

	.older {
		margin: 0;
		align-self: center;
		font-size: 12px;
		color: var(--text-tertiary);
	}
</style>
