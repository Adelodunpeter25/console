<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import type { SessionRow } from "$lib/index.ts";
	import { formatTimeAgo } from "$lib/shared/time.ts";
	import StatusIcon from "../components/StatusIcon.svelte";
	import { STATUS_LOOK } from "../utils/row-status.ts";

	/** What the sidebar shows beside a chat row when the pointer rests on it, as the desktop's session card does. */
	let {
		row,
		project,
		settled,
		anchor,
		onenter,
		onleave,
	}: { row: SessionRow; project: string; settled: boolean; anchor: DOMRect; onenter: () => void; onleave: () => void } = $props();

	const session = $derived(row.session);
	const look = $derived(row.status === "quiet" ? undefined : STATUS_LOOK[row.status]);
	const status = $derived(look?.label ?? (settled ? "Settled" : "Idle"));
	const created = $derived(session.createdAt > 0 ? formatTimeAgo(session.createdAt) : "recently");
	const updated = $derived.by(() => {
		if (session.updatedAt <= 0) return "updated recently";
		const ago = formatTimeAgo(session.updatedAt);
		return ago === "just now" ? "updated now" : `updated ${ago}`;
	});
	const branch = $derived(session.worktree?.branch || undefined);
	const box = $derived(session.box?.name || undefined);

	// Beside the row, level with its top, and kept inside the window.
	const place = (node: HTMLElement) => {
		document.body.append(node);
		const height = node.getBoundingClientRect().height;
		node.style.left = `${anchor.right + 6}px`;
		node.style.top = `${Math.min(Math.max(8, anchor.top), window.innerHeight - height - 8)}px`;
		return () => node.remove();
	};
</script>

<div class="card" {@attach place} role="tooltip" onpointerenter={onenter} onpointerleave={onleave}>
	<div class="head">
		<div class="title">{session.title || "Untitled chat"}</div>
		<div class="sub">Created {created}, {updated}</div>
	</div>
	<div class="rule"></div>
	<div class="line">
		<span class="key">Project</span>
		{#if project === "No Project"}
			<span class="none">No Project</span>
		{:else}
			<span class="value"><Icon name="folder" size={13} /><span class="text">{project}</span></span>
		{/if}
	</div>
	{#if branch || box}
		<div class="line">
			<span class="key">{branch ? "Branch" : "Box"}</span>
			<span class="value">
				{#if branch}<Icon name="git-branch" size={13} />{:else}<Icon name="box" size={13} />{/if}
				<span class="text">{branch ? `${branch} (worktree)` : box}</span>
			</span>
		</div>
	{/if}
	<div class="line">
		<span class="key">Status</span>
		<span class="value">
			{#if look}
				<span class={["mark", look.spin && "spin"]} style:color={look.color}><Icon name={look.icon} size={14} /></span>
			{:else}
				<span class={["dot", !settled && "ghost"]}></span>
			{/if}
			<span class="text">{status}</span>
		</span>
	</div>
</div>

<style>
	.card {
		position: fixed;
		z-index: 100;
		width: 290px;
		display: flex;
		flex-direction: column;
		gap: 4px;
		padding: 10px;
		border: 1px solid var(--border-strong);
		border-radius: 8px;
		background: var(--menu);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
	}

	.head {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}

	.title {
		font-size: 13px;
		font-weight: 600;
		line-height: 17px;
		color: var(--text);
	}

	.sub {
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.rule {
		height: 1px;
		background: var(--border);
	}

	.line {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: 12px;
	}

	.key {
		flex: none;
		width: 60px;
		color: var(--text-tertiary);
	}

	.value {
		display: flex;
		align-items: center;
		flex: 1;
		min-width: 0;
		gap: 5px;
		color: var(--text-secondary);
	}

	.value :global(.ui-icon) {
		flex: none;
		color: var(--text-tertiary);
	}

	.text,
	.none {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.none {
		flex: 1;
		color: var(--text-tertiary);
	}

	.mark {
		display: flex;
		width: 14px;
		height: 14px;
		align-items: center;
		justify-content: center;
	}

		.spin {
		animation: turn 1s linear infinite;
	}

	.dot {
		width: 7px;
		height: 7px;
		margin: 0 3.5px;
		border-radius: 50%;
		background: var(--text-tertiary);
	}

	.dot.ghost {
		background: var(--text-ghost);
	}

	@keyframes turn {
		to {
			transform: rotate(360deg);
		}
	}
</style>
