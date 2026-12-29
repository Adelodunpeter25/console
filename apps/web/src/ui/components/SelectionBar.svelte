<script lang="ts">
	import { Copy, CornerDownRight } from "@lucide/svelte";
	import { copyText, quoted } from "../utils/clipboard.ts";
	import { useChat } from "../utils/chat-context.ts";

	let { root }: { root: HTMLElement | undefined } = $props();

	const chat = useChat();

	let text = $state("");
	let spot = $state<{ x: number; y: number }>();

	function read() {
		const selection = getSelection();
		const range = selection && !selection.isCollapsed && selection.rangeCount ? selection.getRangeAt(0) : undefined;
		if (!range || !root?.contains(range.commonAncestorContainer) || !selection?.toString().trim()) {
			spot = undefined;
			return;
		}
		text = selection.toString();
		const box = range.getBoundingClientRect();
		spot = { x: Math.min(Math.max(box.right, 90), innerWidth - 90), y: Math.max(box.top - 38, 8) };
	}

	const done = (after: () => void) => () => {
		after();
		getSelection()?.removeAllRanges();
		spot = undefined;
	};
</script>

<svelte:document onselectionchange={read} />

{#if spot}
	<div class="bar" style:left="{spot.x}px" style:top="{spot.y}px" role="toolbar" aria-label="Selection">
		{#if chat?.cite}
			<button type="button" title="Reply" onmousedown={(e) => e.preventDefault()} onclick={done(() => chat.cite?.(quoted(text)))}>
				<CornerDownRight size={14} />
			</button>
		{/if}
		<button type="button" title="Copy" onmousedown={(e) => e.preventDefault()} onclick={done(() => void copyText(text))}>
			<Copy size={14} />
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
		border: 1px solid var(--border-strong);
		border-radius: 9px;
		background: var(--raised);
		box-shadow: 0 8px 20px rgba(0, 0, 0, 0.45);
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
		background: var(--hover);
	}
</style>
