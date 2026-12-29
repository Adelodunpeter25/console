<script lang="ts">
	import { Folder, GitBranch } from "@lucide/svelte";
	import type { ChatController, ServerHandle } from "$lib/index.ts";
	import { baseName } from "$lib/shared/path.ts";
	import UsageMeter from "../components/UsageMeter.svelte";

	let { chat, handle, sessionId }: { chat: ChatController; handle: ServerHandle; sessionId: string } = $props();

	const session = $derived(handle.sessions.items.find((item) => item.id === sessionId));
	const project = $derived(session?.worktree ? session.worktree.repo : session?.cwd ? baseName(session.cwd) : undefined);
	const branch = $derived(session?.worktree?.branch);
</script>

<div class="footer">
	<div class="bar">
		{#if project}<span class="chip"><Folder size={11} /><span class="label">{project}</span></span>{/if}
		{#if branch}<span class="chip"><GitBranch size={11} /><span class="label">{branch}</span></span>{/if}
		<span class="spacer"></span>
		<UsageMeter {chat} {handle} />
	</div>
</div>

<style>
	.footer {
		padding: 4px 20px 8px;
		background: var(--composer);
	}

	.bar {
		display: flex;
		align-items: center;
		gap: 2px;
		width: 768px;
		max-width: 100%;
		height: 28px;
		margin: 0 auto;
		padding: 0 10px;
		font-size: 11px;
		line-height: 14px;
	}

	.chip {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 24px;
		max-width: 200px;
		padding: 0 7px;
		border-radius: 6px;
		color: var(--text-secondary);
	}

	.chip :global(svg) {
		flex: none;
		color: var(--text-tertiary);
	}

	.label {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.spacer {
		flex: 1;
	}
</style>
