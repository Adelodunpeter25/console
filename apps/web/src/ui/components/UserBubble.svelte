<script lang="ts">
	import type { UserMessage } from "$lib/index.ts";
	import { splitMentions } from "../utils/mentions.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { mentionKind } from "$lib/shared/composer/mentions.ts";
	import MentionIcon from "./MentionIcon.svelte";
	import MessageActions from "./MessageActions.svelte";
	import PlanStripes from "./PlanStripes.svelte";

	let { message, onpreview }: { message: UserMessage; onpreview?: (url: string) => void } = $props();

	const chat = useChat();

	// The desktop's rule: past 8 lines of about 64 characters, the text folds behind Show more.
	const FOLDED_LINES = 8;
	const CHARS_PER_LINE = 64;
	const LINE_PX = 20;
	const lineCount = (text: string) =>
		text.split("\n").reduce((sum, line) => sum + Math.max(1, Math.ceil([...line].length / CHARS_PER_LINE)), 0);

	// Skills, chats and models show only their name; the `/`, `$` or `#` stays in the text sent.
	const chipName = (path: string, label: string) =>
		mentionKind(path) === "file" || mentionKind(path) === "image" ? label : label.slice(1);

	let expanded = $state(false);

	const foldable = $derived(lineCount(message.displayText) > FOLDED_LINES);
	const folded = $derived(foldable && !expanded);
	const segments = $derived(splitMentions(message.displayText, message.mentions));
	const pictures = $derived(
		message.attachments.flatMap(({ data, mimeType }) =>
			data.startsWith("ref:") ? [] : [`data:${mimeType};base64,${data}`],
		),
	);
	const refs = $derived(message.attachments.flatMap(({ data }) => (data.startsWith("ref:") ? [data.slice(4)] : [])));

	let loaded = $state<string[]>([]);
	$effect(() => {
		const sessions = chat?.client.sessions;
		if (!sessions || !refs.length) return;
		let stale = false;
		Promise.all(refs.map((ref) => sessions.image(chat.sessionId, ref).then((bytes) => URL.createObjectURL(new Blob([bytes as BlobPart]))))).then(
			(urls) => {
				if (!stale) loaded = urls;
			},
			() => {},
		);
		return () => {
			stale = true;
		};
	});
	const shown = $derived([...pictures, ...loaded]);
</script>

<div class="row message">
	{#if shown.length}
		<div class="pictures">
			{#each shown as src, index (index)}
				<button type="button" class="picture" onclick={() => onpreview?.(src)}>
					<img {src} alt="Attachment {index + 1}" />
				</button>
			{/each}
		</div>
	{/if}
	{#if message.displayText.trim()}
		<div class="bubble" data-selectable>{#if message.approvalMode === "plan-mode"}<PlanStripes radius={11} />{/if}<div class="body" style:max-height={folded ? `${FOLDED_LINES * LINE_PX}px` : undefined}>{#each segments as segment, index (index)}{#if segment.type === "chip"}<span class="chip"><MentionIcon path={segment.path} size={11} /><span class="label">{chipName(segment.path, segment.label)}</span></span>{:else}{segment.text}{/if}{/each}</div>
			{#if foldable}
				<button type="button" class="toggle" onclick={() => (expanded = !expanded)}>{expanded ? "Show less" : "Show more"}</button>
			{/if}
		</div>
	{/if}
	<MessageActions text={message.content} createdAt={message.createdAt} align="end" />
</div>

<style>
	.row {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		gap: 3px;
	}

	.pictures {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 6px;
	}

	.picture {
		padding: 0;
		border: 1px solid var(--border);
		border-radius: 10px;
		overflow: hidden;
		background: var(--inset);
		cursor: zoom-in;
	}

	.picture img {
		display: block;
		max-width: 240px;
		max-height: 200px;
	}

	.bubble {
		position: relative;
		isolation: isolate;
		max-width: 540px;
		padding: 9px 14px;
		border: 1px solid var(--user-bubble-border);
		border-radius: 12px;
		background: var(--user-bubble);
		font-size: 14px;
		line-height: 20px;
	}

	.body {
		overflow: hidden;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	.toggle {
		display: block;
		padding: 4px 0 0;
		border: 0;
		background: transparent;
		font-size: 12px;
		color: var(--accent);
		cursor: pointer;
	}

	.chip {
		display: inline-flex;
		vertical-align: bottom;
		align-items: center;
		gap: 4px;
		max-width: 100%;
		padding: 1px 6px;
		border: 1px solid rgba(226, 121, 91, 0.28);
		border-radius: 4px;
		background: rgba(226, 121, 91, 0.1);
		font-size: 12.5px;
		line-height: 16px;
		color: var(--accent);
	}

	.label {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
