<script lang="ts">
	import type { FileChange } from "$lib/core/types/session.ts";
	import { baseName } from "$lib/shared/path.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { type DiffRow, diffRows } from "../utils/diff.ts";
	import DiffView from "./DiffView.svelte";
	import FileIcon from "./FileIcon.svelte";

	/** One file an edit or write changed: its name and counts, and the changed lines under them. */
	let { change }: { change: FileChange } = $props();

	const chat = useChat();
	let rows = $state.raw<DiffRow[]>();
	let failed = $state(false);

	$effect(() => {
		if (!chat) return;
		let stale = false;
		chat.client.sessions.changeDiff(chat.sessionId, change.path, change.turnIndex).then(
			(diff) => {
				if (!stale) rows = diff ? diffRows(diff) : [];
			},
			() => {
				if (!stale) failed = true;
			},
		);
		return () => {
			stale = true;
		};
	});
</script>

<div class="block">
	<div class="title">
		<span class="file"><FileIcon path={change.path} iconKey={change.iconKey} size={13} /><span class="name">{baseName(change.path)}</span></span>
		<span class="counts"><span class="added">+{change.additions}</span><span class="removed">-{change.deletions}</span></span>
	</div>
	{#if failed}
		<p class="note">The changes could not be loaded.</p>
	{:else if !rows}
		<p class="note">Loading…</p>
	{:else if rows.length}
		<div class="lines"><DiffView {rows} maxHeight={240} /></div>
	{/if}
</div>

<style>
	.block {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.title {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}

	.file {
		display: flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
	}

	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-family: var(--font-mono);
		font-size: 10.5px;
		font-weight: 500;
		color: var(--text-secondary);
	}

	.counts {
		display: flex;
		gap: 8px;
		font-size: 10px;
		font-weight: 600;
	}

	.added {
		color: var(--success);
	}

	.removed {
		color: var(--danger);
	}

	.lines {
		overflow: hidden;
		border-radius: 5px;
		background: var(--inset);
	}

	.note {
		margin: 0;
		font-size: 11px;
		color: var(--text-tertiary);
	}
</style>
