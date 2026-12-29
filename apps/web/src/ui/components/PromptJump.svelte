<script lang="ts">
	import { ArrowDown, List } from "@lucide/svelte";
	import type { SessionPrompt } from "$lib/index.ts";
	import { formatTimeAgo } from "$lib/shared/time.ts";

	/** The pill at the bottom right of the transcript: a prompt list, and while scrolled away, a way back down. */
	let {
		prompts,
		atBottom,
		visible,
		onrequest,
		onjump,
		ondown,
	}: {
		prompts: readonly SessionPrompt[];
		atBottom: boolean;
		visible: boolean;
		onrequest: () => void;
		onjump: (promptId: string) => void;
		ondown: () => void;
	} = $props();

	const ROW = 34;
	const MAX_ROWS = 7;

	let open = $state(false);
	let list = $state<HTMLElement>();
	let hovered = $state(false);

	const both = $derived(!atBottom);
	const shown = $derived(visible || hovered || open);
	const height = $derived(Math.max(1, Math.min(prompts.length, MAX_ROWS)) * ROW + 8);

	function toggle() {
		open = !open;
		if (open) {
			onrequest();
			queueMicrotask(() => list?.scrollTo({ top: list.scrollHeight }));
		}
	}

	function pick(id: string) {
		open = false;
		onjump(id);
	}
</script>

<svelte:window onkeydown={(event) => open && event.key === "Escape" && (event.stopPropagation(), (open = false))} />

{#if open}<button type="button" class="backdrop" aria-label="Close prompt list" onclick={() => (open = false)}></button>{/if}

<div class="zone" role="group" onpointerenter={() => (hovered = true)} onpointerleave={() => (hovered = false)}>
	{#if open}
		<div class="popup" style:height="{height}px" bind:this={list} role="listbox">
			{#if prompts.length === 0}
				<p class="loading">Loading…</p>
			{:else}
				{#each prompts as prompt (prompt.id)}
					<button type="button" class="prompt" onclick={() => pick(prompt.id)}>
						<span class="text">{prompt.preview}</span>
						{#if prompt.createdAt > 0}<span class="age">{formatTimeAgo(prompt.createdAt)}</span>{/if}
					</button>
				{/each}
			{/if}
		</div>
	{/if}
	{#if shown}
		<div class="pill">
			<button type="button" class={["end", both && "left"]} title="Jump to prompt" aria-label="Jump to prompt" onclick={toggle}>
				<List size={14} />
			</button>
			{#if both}
				<span class="rule"></span>
				<button type="button" class="end right" title="Scroll to bottom" aria-label="Scroll to bottom" onclick={ondown}>
					<ArrowDown size={14} />
				</button>
			{/if}
		</div>
	{/if}
</div>

<style>
	.backdrop {
		position: absolute;
		inset: 0;
		z-index: 19;
		padding: 0;
		border: 0;
		background: transparent;
		cursor: default;
	}

	.zone {
		position: absolute;
		right: 0;
		bottom: 0;
		z-index: 20;
		display: flex;
		justify-content: flex-end;
		width: 70px;
		height: 31px;
	}

	.pill {
		display: flex;
		align-items: center;
		overflow: hidden;
		height: 31px;
		border: 1px solid var(--border);
		border-radius: 15.5px;
		background: var(--raised);
	}

	.end {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 29px;
		height: 29px;
		padding: 0;
		border: 0;
		border-radius: 14.5px;
		background: transparent;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.left {
		border-top-right-radius: 0;
		border-bottom-right-radius: 0;
	}

	.right {
		border-top-left-radius: 0;
		border-bottom-left-radius: 0;
	}

	.end:hover {
		background: var(--overlay-strong);
	}

	.rule {
		flex: none;
		width: 1px;
		height: 16px;
		background: var(--border);
	}

	.popup {
		position: absolute;
		right: 0;
		bottom: 41px;
		z-index: 21;
		width: 340px;
		max-width: 100%;
		padding: 4px;
		border: 1px solid var(--border);
		border-radius: 12px;
		background: var(--raised);
		overflow-y: auto;
	}

	.prompt {
		display: flex;
		align-items: center;
		gap: 12px;
		width: 100%;
		height: 34px;
		flex: none;
		padding: 0 12px;
		border: 0;
		border-radius: 8px;
		background: transparent;
		text-align: left;
		cursor: pointer;
	}

	.prompt:hover {
		background: var(--overlay-strong);
	}

	.text {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 13px;
		color: var(--text);
	}

	.age {
		flex: none;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.loading {
		margin: 0;
		padding: 7px 12px;
		font-size: 13px;
		color: var(--text-tertiary);
	}
</style>
