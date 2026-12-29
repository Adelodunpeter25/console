<script lang="ts">
	import { Bell, CalendarDays, Sparkles, Zap } from "@lucide/svelte";
	import type { UserMessage } from "$lib/index.ts";
	import { splitMentions } from "../utils/mentions.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { mentionKind } from "$lib/shared/composer/mentions.ts";
	import { Crosshair } from "@lucide/svelte";
	import { formatSelectorLabel } from "$lib/shared/format.ts";
	import { baseName } from "$lib/shared/path.ts";
	import { previewable } from "$lib/shared/composer/previewable.ts";
	import { imageNumber } from "$lib/shared/composer/mentions.ts";
	import { chipHover } from "../utils/chip-hover.svelte.ts";
	import ChipCard from "./ChipCard.svelte";
	import MentionIcon from "./MentionIcon.svelte";
	import MessageActions from "./MessageActions.svelte";
	import ProviderIcon from "./ProviderIcon.svelte";
	import { providerColor } from "../utils/provider-icons.ts";
	import PlanStripes from "./PlanStripes.svelte";

	let { message, onpreview }: { message: UserMessage; onpreview?: (url: string) => void } = $props();

	const chat = useChat();

	// The desktop's rule: past 8 lines of about 64 characters, the text folds behind Show more.
	const FOLDED_LINES = 8;
	const CHARS_PER_LINE = 64;
	const LINE_PX = 20;
	const lineCount = (text: string) =>
		text.split("\n").reduce((sum, line) => sum + Math.max(1, Math.ceil([...line].length / CHARS_PER_LINE)), 0);

	// A message another chat or the server sent: "Message from <chat>" above the bubble, or a badge inside it.
	const FROM = "Message from ";
	const from = $derived(message.source?.startsWith(FROM) ? message.source.slice(FROM.length) : undefined);
	const badge = $derived.by(() => {
		const source = message.source;
		if (!source || source.startsWith(FROM)) return undefined;
		if (source === "automation") return { icon: "calendar", label: "Scheduled run" } as const;
		if (source === "webhook") return { icon: "zap", label: "Webhook event" } as const;
		return { icon: "bell", label: source } as const;
	});

	// Skills, chats and models show only their name; the `/`, `$` or `#` stays in the text sent.
	const chipName = (path: string, label: string) =>
		mentionKind(path) === "file" || mentionKind(path) === "image" ? label : label.slice(1);

	// What the message carries besides its text: attached code comments, and elements picked in the browser.
	const comments = $derived(message.mentions.filter((mention) => mention.kind === "file_comment"));
	const picked = $derived(
		message.annotations.map((annotation) => {
			const { componentName: name, sourceLocation: source } = annotation;
			const label = name && source ? `<${name} />  •  ${source}` : name ? `<${name} />` : source ? source : formatSelectorLabel(annotation.selector);
			const comment = annotation.userComment.trim();
			return {
				label: comment ? `${label}  "${comment}"` : label,
				title: comment ? `${label}\n${comment}` : label,
				picture: annotation.screenshotBase64 ? `data:image/png;base64,${annotation.screenshotBase64}` : undefined,
			};
		}),
	);

	const hover = chipHover();
	const cardable = (path: string) => imageNumber({ path, label: "" }) !== undefined || previewable(path);
	function over(event: PointerEvent, path: string) {
		if (cardable(path)) hover.chip({ path, anchor: (event.currentTarget as HTMLElement).getBoundingClientRect() });
	}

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
	const pictureList = $derived(shown);
</script>

<svelte:document onscrollcapture={() => hover.shown && hover.dismiss()} />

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
	{#each picked as pick, index (index)}
		<div class="annotation">
			{#if pick.picture}
				<button type="button" class="thumb" aria-label="Preview the picked element" onclick={() => pick.picture && onpreview?.(pick.picture)}><img src={pick.picture} alt="" /></button>
			{/if}
			<span class="chip" title={pick.title}><Crosshair size={11} /><span class="label">{pick.label}</span></span>
		</div>
	{/each}
	{#if from}
		<div class="from">
			<span class="from-label">Message from</span>
			{#if message.sourceProvider}
				<span style:color={providerColor(message.sourceProvider)}><ProviderIcon provider={message.sourceProvider} size={14} /></span>
			{:else}
				<Sparkles size={14} />
			{/if}
			<span class="from-title">{from}</span>
		</div>
	{/if}
	{#if comments.length}
		<div class="comments">
			{#each comments as comment, index (index)}
				<span class="chip" title={comment.comment}><MentionIcon path={comment.path} size={11} /><span class="label">{baseName(comment.path)} +{(comment.lines ?? "").replace("–", "-")}</span></span>
			{/each}
		</div>
	{/if}
	{#if message.displayText.trim()}
		<div class="bubble" data-selectable>{#if message.approvalMode === "plan-mode"}<PlanStripes radius={11} />{/if}{#if badge}<div class="badge">{#if badge.icon === "calendar"}<CalendarDays size={11.5} />{:else if badge.icon === "zap"}<Zap size={11.5} />{:else}<Bell size={11.5} />{/if}<span>{badge.label}</span></div>{/if}<div class="body" style:max-height={folded ? `${FOLDED_LINES * LINE_PX}px` : undefined}>{#each segments as segment, index (index)}{#if segment.type === "chip"}<span class="chip" role="presentation" onpointerenter={(event) => over(event, segment.path)} onpointerleave={() => hover.chip(undefined)} onclick={() => hover.dismiss()}><MentionIcon path={segment.path} size={11} /><span class="label">{chipName(segment.path, segment.label)}</span></span>{:else}{segment.text}{/if}{/each}</div>
			{#if foldable}
				<button type="button" class="toggle" onclick={() => (expanded = !expanded)}>{expanded ? "Show less" : "Show more"}</button>
			{/if}
		</div>
	{/if}
	{#if hover.shown}
		<ChipCard path={hover.shown.path} anchor={hover.shown.anchor} pictures={pictureList} onenter={() => hover.card(true)} onleave={() => hover.card(false)} />
	{/if}
	<MessageActions text={message.content} createdAt={message.createdAt} align="end" />
</div>

<style>
	.annotation {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		gap: 4px;
	}

	.thumb {
		width: 80px;
		height: 80px;
		padding: 0;
		border: 1px solid var(--user-bubble-border);
		border-radius: 9px;
		overflow: hidden;
		background: var(--overlay);
		cursor: default;
	}

	.thumb img {
		width: 100%;
		height: 100%;
		object-fit: contain;
	}

	.comments {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 6px;
		max-width: 540px;
	}

	.from {
		display: flex;
		align-items: center;
		gap: 6px;
		max-width: 540px;
		color: var(--text-secondary);
	}

	.from-label {
		flex: none;
		font-size: 12px;
		color: var(--text-ghost);
	}

	.from-title {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 13px;
		font-weight: 500;
		color: var(--text);
	}

	.badge {
		display: flex;
		align-items: center;
		gap: 5px;
		padding-bottom: 4px;
		font-size: 11px;
		font-weight: 600;
		color: var(--accent);
	}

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
