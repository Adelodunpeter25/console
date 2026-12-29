<script lang="ts">
	import Icon from "./Icon.svelte";
	import { useChat } from "../utils/chat-context.ts";
	import { citeQuote, copyText } from "../utils/clipboard.ts";
	import { windowShortcuts } from "../utils/shortcuts.ts";

	let { root }: { root: HTMLElement | undefined } = $props();

	const chat = useChat();

	let text = $state("");
	let spot = $state<{ x: number; y: number }>();

	function read() {
		const selection = getSelection();
		const range = selection && !selection.isCollapsed && selection.rangeCount ? selection.getRangeAt(0) : undefined;
		const inside = range && root?.contains(range.commonAncestorContainer);
		if (!range || !inside || !selection?.toString().trim()) {
			spot = undefined;
			return;
		}
		text = selection.toString();
		// The strip sits above the last line of the selection, flush with its right end.
		const lines = range.getClientRects();
		const last = lines[lines.length - 1] ?? range.getBoundingClientRect();
		const first = lines[0] ?? last;
		const above = first.top - 34;
		spot = { x: Math.max(last.right + 2, 70), y: above < 8 ? last.bottom + 4 : above };
	}

	function clear() {
		getSelection()?.removeAllRanges();
		spot = undefined;
	}

	function reply() {
		const quote = citeQuote(text);
		if (!quote || !chat?.cite) return;
		chat.cite(quote);
		clear();
	}

	function copy() {
		void copyText(text);
		clear();
	}

	// R and C act on the selection while its strip is up, as on the desktop; not while typing.
	$effect(() =>
		windowShortcuts({
			r: (event) => act(event, reply),
			c: (event) => act(event, copy),
			"$mod+c": (event) => act(event, copy),
			Escape: () => spot && clear(),
		}),
	);

	function act(event: KeyboardEvent, run: () => void) {
		const target = event.target as HTMLElement | null;
		if (!spot || target?.closest("input, textarea, [contenteditable]")) return;
		event.preventDefault();
		run();
	}
</script>

<svelte:document onselectionchange={read} />

{#if spot}
	<div class="bar" style:left="{spot.x}px" style:top="{spot.y}px" role="toolbar" aria-label="Selection">
		{#if chat?.cite}
			<button type="button" title="Reply  r" aria-label="Reply" onmousedown={(e) => e.preventDefault()} onclick={reply}>
				<Icon name="reply" size={12} />
			</button>
		{/if}
		<button type="button" title="Copy  c" aria-label="Copy" onmousedown={(e) => e.preventDefault()} onclick={copy}>
			<Icon name="copy" size={12} />
		</button>
	</div>
{/if}

<style>
	.bar {
		position: fixed;
		z-index: 40;
		transform: translateX(-100%);
		display: flex;
		gap: 2px;
		padding: 3px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--raised);
		box-shadow: 0 2px 6px rgba(0, 0, 0, 0.4);
	}

	button {
		display: flex;
		width: 24px;
		height: 24px;
		align-items: center;
		justify-content: center;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-secondary);
		cursor: pointer;
	}

	button:hover {
		background: var(--overlay-strong);
	}
</style>
