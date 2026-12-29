<script lang="ts">
	import type { ComposerMention, MentionStatus } from "$lib/shared/composer/mentions.ts";
	import { CHIP_SLOT } from "$lib/state/composer.ts";
	import { mentionKind } from "$lib/shared/composer/mentions.ts";
	import { splitMentions } from "../utils/mentions.ts";
	import MentionIcon from "./MentionIcon.svelte";

	/**
	 * Sits under a transparent textarea and paints its chips: the pill, and the icon in the room the
	 * text keeps free before each label. The icon becomes an X under the pointer, and a click on it
	 * removes the chip, as on the desktop.
	 */
	let {
		text,
		mentions,
		uploads,
		target,
		iconSize = 14,
		onremove,
	}: {
		text: string;
		mentions: readonly ComposerMention[];
		uploads: ReadonlyMap<string, MentionStatus>;
		target: HTMLTextAreaElement | undefined;
		iconSize?: number;
		onremove: (mention: ComposerMention) => void;
	} = $props();

	let hovered = $state<number>();

	// Each chip is taken with the slot of figure spaces before it, which is drawn as its icon's room.
	const parts = $derived(
		splitMentions(text, mentions).map((part, at, all) => {
			const next = all[at + 1];
			if (part.type === "text") {
				return { ...part, text: next?.type === "chip" && part.text.endsWith(CHIP_SLOT) ? part.text.slice(0, -CHIP_SLOT.length) : part.text };
			}
			const before = all[at - 1];
			return { ...part, slotted: before?.type === "text" && before.text.endsWith(CHIP_SLOT) };
		}),
	);

	/** The chip under the pointer, and whether the pointer is on its icon. */
	function chipAt(x: number, y: number) {
		for (const mark of target?.parentElement?.querySelectorAll<HTMLElement>("mark[data-index]") ?? []) {
			for (const [at, rect] of [...mark.getClientRects()].entries()) {
				if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) continue;
				return { index: Number(mark.dataset.index), onIcon: at === 0 && x < rect.left + iconSize + 8 };
			}
		}
	}

	/** Skills, chats and models keep their `/`, `$` or `#` in the text, but the chip shows only the name. */
	const prefixed = (path: string) => mentionKind(path) !== "file" && mentionKind(path) !== "image";

	$effect(() => {
		const area = target;
		if (!area) return;
		const move = (event: MouseEvent) => {
			const hit = chipAt(event.clientX, event.clientY);
			hovered = hit?.index;
			area.style.cursor = hit?.onIcon ? "pointer" : "";
		};
		const leave = () => (hovered = undefined);
		const down = (event: MouseEvent) => {
			if (event.button !== 0 || event.detail !== 1) return;
			const hit = chipAt(event.clientX, event.clientY);
			const mention = hit?.onIcon ? mentions.toSorted((a, b) => a.start - b.start)[hit.index] : undefined;
			if (!mention) return;
			event.preventDefault();
			hovered = undefined;
			onremove(mention);
		};
		area.addEventListener("mousemove", move);
		area.addEventListener("mouseleave", leave);
		area.addEventListener("mousedown", down);
		return () => {
			area.removeEventListener("mousemove", move);
			area.removeEventListener("mouseleave", leave);
			area.removeEventListener("mousedown", down);
		};
	});
</script>

	{#each parts as part, at (at)}
	{#if part.type === "chip"}
		{#if part.slotted}
			<mark data-index={part.index}>{CHIP_SLOT}{#if prefixed(part.path)}<span class="prefix">{part.label[0]}</span>{part.label.slice(1)}{:else}{part.label}{/if}<span class="icon" style:left="3px"><MentionIcon path={part.path} size={iconSize} hovered={hovered === part.index} status={uploads.get(part.path)} /></span></mark>
		{:else}
			<mark data-index={part.index}>{part.label}</mark>
		{/if}
	{:else}{part.text}{/if}
{/each}

<style>
	mark {
		position: relative;
		/* A ring, not a border: a border would widen the line and drift from the textarea's own. */
		box-shadow: inset 0 0 0 1px rgba(226, 121, 91, 0.28);
		border-radius: 4px;
		padding: 1px 0;
		/* Opaque, since it is drawn over the textarea's own copy of the label. */
		background: color-mix(in srgb, var(--accent) 10%, var(--composer));
		color: var(--accent);
		-webkit-box-decoration-break: clone;
		box-decoration-break: clone;
	}

	.prefix {
		color: transparent;
	}

	.icon {
		position: absolute;
		top: 50%;
		display: flex;
		transform: translateY(-50%);
	}
</style>
