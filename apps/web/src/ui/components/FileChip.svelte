<script lang="ts">
	import { Popover } from "bits-ui";
	import type { FileChange } from "$lib/index.ts";
	import { baseName } from "$lib/shared/path.ts";
	import { useChat } from "../utils/chat-context.ts";
	import { type DiffRow, diffRows } from "../utils/diff.ts";
	import DiffView from "./DiffView.svelte";
	import FileIcon from "./FileIcon.svelte";

	let { change }: { change: FileChange } = $props();

	const chat = useChat();

	let open = $state(false);
	let rows = $state.raw<DiffRow[]>();
	let failed = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	function hover(on: boolean) {
		clearTimeout(timer);
		timer = setTimeout(() => (open = on), on ? 250 : 120);
	}

	$effect(() => {
		if (!open || rows || !chat) return;
		chat.client.sessions
			.changeDiff(chat.sessionId, change.path, change.turnIndex)
			.then(
				(diff) => (rows = diff ? diffRows(diff) : []),
				() => (failed = true),
			);
	});
</script>

<Popover.Root bind:open>
	<Popover.Trigger
		class="chip"
		title={change.path}
		onpointerenter={() => hover(true)}
		onpointerleave={() => hover(false)}
	>
		<FileIcon path={change.path} iconKey={change.iconKey} size={13} />
		<span class="name">{baseName(change.path)}</span>
		{#if change.additions || change.deletions}
			<span class="added">+{change.additions}</span>
			<span class="removed">-{change.deletions}</span>
		{/if}
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content
			class="popover"
			side="top"
			align="start"
			sideOffset={6}
			collisionPadding={12}
			onpointerenter={() => hover(true)}
			onpointerleave={() => hover(false)}
			onOpenAutoFocus={(event) => event.preventDefault()}
		>
			<div class="head">
				<FileIcon path={change.path} iconKey={change.iconKey} size={13} />
				<span class="path">{change.path}</span>
			</div>
			{#if failed}
				<p class="note">The changes could not be loaded.</p>
			{:else if !rows}
				<p class="note">Loading…</p>
			{:else if rows.length === 0}
				<p class="note">No line changes to show.</p>
			{:else}
				<DiffView {rows} />
			{/if}
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	:global(.chip) {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		max-width: 100%;
		padding: 4px 9px;
		border: 1px solid var(--border);
		border-radius: 7px;
		background: transparent;
		font-size: 12px;
		color: var(--text-secondary);
		cursor: default;
	}

	:global(.chip:hover) {
		background: var(--hover);
	}

	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.added {
		color: var(--success);
		font-size: 11px;
		font-weight: 600;
	}

	.removed {
		color: var(--danger);
		font-size: 11px;
		font-weight: 600;
	}

	:global(.popover) {
		z-index: 50;
		width: min(640px, calc(100vw - 24px));
		border: 1px solid var(--border-strong);
		border-radius: 10px;
		background: var(--inset);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
		overflow: hidden;
		outline: 0;
	}

	.head {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 32px;
		padding: 0 12px;
		border-bottom: 1px solid var(--border);
		font-size: 12px;
		color: var(--text-secondary);
	}

	.path {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.note {
		margin: 0;
		padding: 14px 12px;
		font-size: 12px;
		color: var(--text-tertiary);
	}
</style>
