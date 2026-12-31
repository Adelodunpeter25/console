<script lang="ts">
	import { untrack } from "svelte";
	import type { GitFileChange, ServerHandle } from "$lib/index.ts";
	import { formatTimeAgo } from "$lib/shared/time.ts";
	import DiffView from "../components/DiffView.svelte";
	import Icon from "../components/Icon.svelte";
	import FileIcon from "../components/FileIcon.svelte";
	import { badgeColor, badgeForCode, badgeLabel } from "../utils/git-badges.ts";
	import { languageForPath } from "../utils/language.ts";
	import type { DiffRow } from "../utils/diff.ts";

	let { handle, cwd }: { handle: ServerHandle; cwd: string } = $props();

	type Commit = { sha: string; shortSha: string; subject: string; author: string; date: string };

	/** A commit sha reviews that commit; undefined reviews the working tree. */
	let commit = $state<string>();
	let commitInfo = $state<Commit>();
	let rows = $state<readonly GitFileChange[]>([]);
	let isRepository = $state(true);
	let loading = $state(false);
	let error = $state<string>();
	/** Files whose patch is opened inline, like the desktop's review tab. */
	let expanded = $state<Set<string>>(new Set());
	let diffs = $state<Map<string, readonly DiffRow[]>>(new Map());
	let diffErrors = $state<Set<string>>(new Set());
	let diffNotes = $state<Map<string, string>>(new Map());
	let pickerOpen = $state(false);
	let query = $state("");
	let commits = $state<Commit[]>([]);
	let commitsLoading = $state(false);
	let hasMore = $state(false);

	const commitLabel = $derived(commit ? (commitInfo?.subject ?? commit.slice(0, 7)) : "Working tree");
	const commitTime = $derived(commitInfo ? `${formatTimeAgo(Date.parse(commitInfo.date))} · ${commitInfo.author}` : undefined);
	const totalAdditions = $derived(rows.reduce((sum, row) => sum + (row.additions ?? 0), 0));
	const totalDeletions = $derived(rows.reduce((sum, row) => sum + (row.deletions ?? 0), 0));

	const baseName = (path: string) => path.split(/[/\\]/).at(-1) ?? path;
	/** Parent dir shortened to its last three segments, as the desktop displays it. */
	function shortParentDir(path: string): string {
		const parent = path.replace(/[/\\][^/\\]*$/, "");
		if (!parent) return "";
		const segments = parent.split(/[/\\]/).filter(Boolean);
		if (segments.length <= 3 || parent.length <= 28) return parent;
		return `…/${segments.slice(-3).join("/")}`;
	}

	const signature = (list: readonly GitFileChange[]) => JSON.stringify(list.map((f) => [f.path, f.status, f.additions, f.deletions]));
	let lastSignature = "";

	function key(path: string) {
		return `${commit ?? "worktree"}:${path}`;
	}

	async function fetchDiffs(paths: Iterable<string>) {
		const wantedCommit = commit;
		const wantedCwd = cwd;
		for (const path of paths) {
			const k = `${wantedCommit ?? "worktree"}:${path}`;
			if (diffs.has(k) || diffErrors.has(k) || diffNotes.has(k)) continue;
			try {
				const parsed = await handle.client.git.diff(wantedCwd, { file: path, commit: wantedCommit });
				if (commit !== wantedCommit || cwd !== wantedCwd) return;
				const next = new Map(diffs);
				next.set(k, parsed);
				diffs = next;
			} catch (caught) {
				const message = caught instanceof Error ? caught.message : "";
				if (message.includes("too large") || message.includes("binary")) {
					const next = new Map(diffNotes);
					next.set(k, message || "Patch too large to show");
					diffNotes = next;
				} else {
					diffErrors = new Set(diffErrors).add(k);
				}
			}
		}
	}

	async function loadRows() {
		const wantedCommit = commit;
		const wantedCwd = cwd;
		loading = rows.length === 0;
		error = undefined;
		try {
			const [status, history] = await Promise.all([
				wantedCommit ? undefined : handle.client.git.status(wantedCwd),
				wantedCommit ? handle.client.git.commitFiles(wantedCwd, wantedCommit) : undefined,
			]);
			if (commit !== wantedCommit || cwd !== wantedCwd) return;
			if (status) {
				isRepository = status.isRepository;
				rows = status.files;
				commitInfo = undefined;
			} else if (history) {
				rows = history;
			}
			const sig = signature(rows);
			if (sig !== lastSignature) {
				lastSignature = sig;
				// Expanded rows stay open, but their patch is refreshed against the new status.
				if (expanded.size > 0) {
					diffs = new Map();
					diffErrors = new Set();
					diffNotes = new Map();
					void fetchDiffs(expanded);
				}
			}
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the changes.";
		} finally {
			loading = false;
		}
	}

	// The working tree changes under the reader; project commits don't.
	$effect(() => {
		void cwd;
		void commit;
		untrack(() => {
			rows = [];
			expanded = new Set();
			diffs = new Map();
			diffErrors = new Set();
			diffNotes = new Map();
			lastSignature = "";
			commitInfo = commits.find((entry) => entry.sha === commit);
			void loadRows();
		});
		const timer = commit
			? undefined
			: setInterval(() => void untrack(() => loadRows()), 3_000);
		return () => { if (timer) clearInterval(timer); };
	});

	async function loadCommits(loadMore = false) {
		commitsLoading = true;
		try {
			const before = loadMore ? commits.at(-1)?.sha : undefined;
			const page = await handle.client.git.commits(cwd, { limit: 50, query, before });
			commits = loadMore ? [...commits, ...page.commits] : page.commits;
			hasMore = page.hasMore;
		} catch {
			// The picker shows whatever history has already loaded.
		} finally {
			commitsLoading = false;
		}
	}

	$effect(() => {
		if (!pickerOpen) return;
		void query;
		const timer = setTimeout(() => void loadCommits(), query ? 180 : 0);
		return () => clearTimeout(timer);
	});

	function toggle(path: string) {
		const next = new Set(expanded);
		if (next.delete(path)) {
			expanded = next;
			return;
		}
		next.add(path);
		expanded = next;
		void fetchDiffs([path]);
	}

	function pick(sha: string | undefined) {
		pickerOpen = false;
		query = "";
		commitInfo = sha ? commits.find((entry) => entry.sha === sha) : undefined;
		commit = sha;
	}
</script>

<svelte:window
	onkeydown={(event) => { if (event.key === "Escape" && pickerOpen) pickerOpen = false; }}
	onpointerdown={(event) => {
		if (pickerOpen && !(event.target as HTMLElement).closest(".picker, .chip")) pickerOpen = false;
	}}
/>

<div class="review">
	<div class="header">
		<div class="chip-wrap">
			<button type="button" class="chip" class:open={pickerOpen} onclick={() => (pickerOpen = !pickerOpen)}>
				<Icon name={commit ? "git-commit-horizontal" : "file-diff"} size={14} />
				<span class="chip-label">{commitLabel}</span>
				<Icon name="chevron-down" size={12} />
			</button>
			{#if pickerOpen}
				<div class="picker">
					<div class="picker-search">
						<Icon name="search" size={13} />
						<input bind:value={query} placeholder="Search commits…" spellcheck="false" />
					</div>
					<div class="picker-list">
						{#if !query.trim()}
							<button type="button" class={["picker-row", !commit && "picked"]} onclick={() => pick(undefined)}>
								<Icon name="file-diff" size={14} />
								<span class="picker-label">Working tree</span>
							</button>
						{/if}
						{#each commits as entry (entry.sha)}
							<button type="button" class={["picker-row", commit === entry.sha && "picked"]} onclick={() => pick(entry.sha)}>
								<Icon name="git-commit-horizontal" size={14} />
								<span class="picker-label">{entry.subject}</span>
								<span class="picker-sha">{entry.shortSha}</span>
							</button>
						{/each}
						{#if commitsLoading && commits.length === 0}<div class="picker-empty">Loading history…</div>{/if}
						{#if commits.length === 0 && !commitsLoading && query.trim()}<div class="picker-empty">No matching commits</div>{/if}
						{#if hasMore}
							<button type="button" class="more" onclick={() => void loadCommits(true)} disabled={commitsLoading}>
								{commitsLoading ? "Loading…" : "Load more"}
							</button>
						{/if}
					</div>
				</div>
			{/if}
		</div>
		<div class="counts">
			<span class="files-count">{rows.length} {rows.length === 1 ? "file" : "files"}</span>
			{#if totalAdditions > 0}<span class="adds">+{totalAdditions}</span>{/if}
			{#if totalDeletions > 0}<span class="dels">-{totalDeletions}</span>{/if}
			{#if commitTime}<span class="time">{commitTime}</span>{/if}
		</div>
	</div>

	<div class="list">
		{#if error}
			<div class="error">{error}</div>
		{:else if loading && rows.length === 0}
			<div class="empty">Loading changes…</div>
		{:else if rows.length === 0}
			<div class="empty">{commit ? "Nothing changed in this commit" : "No uncommitted changes"}</div>
		{:else}
			{#each rows as row (row.path)}
				{@render entry(row)}
			{/each}
		{/if}
	</div>
</div>

{#snippet entry(row: GitFileChange)}
	{@const isOpen = expanded.has(row.path)}
	{@const badge = badgeForCode(row.status)}
	{@const color = badge ? badgeColor[badge] : "var(--text-secondary)"}
	{@const k = key(row.path)}
	<div class="entry">
		<button type="button" class="row" onclick={() => toggle(row.path)}>
			<div class="left">
				<span class="chevron"><Icon name={isOpen ? "chevron-down" : "chevron-right"} size={11} /></span>
				<FileIcon path={row.path} iconKey={row.iconKey} size={14} />
				<span class="name-title" title={row.path}>{baseName(row.path)}</span>
				<span class="dir" title={row.path}>{shortParentDir(row.path)}</span>
			</div>
			<div class="right">
				{#if row.status !== "R" || (row.additions ?? 0) + (row.deletions ?? 0) > 0}
					<div class="counts">
						<span class="adds">+{row.additions ?? 0}</span>
						<span class="dels">-{row.deletions ?? 0}</span>
					</div>
				{/if}
				<span class="badge" style:border-color={color} style:color={color}>{badge ? badgeLabel[badge] : "?"}</span>
			</div>
		</button>
		{#if isOpen}
			{#if diffs.has(k)}
				<div class="diff"><DiffView rows={diffs.get(k)!} lang={languageForPath(row.path)} maxHeight={10_000} /></div>
			{:else if diffErrors.has(k)}
				<div class="note danger">Could not load this patch</div>
			{:else if diffNotes.has(k)}
				<div class="note">{diffNotes.get(k)}</div>
			{:else}
				<div class="note">Loading patch…</div>
			{/if}
		{/if}
	</div>
{/snippet}

<style>
	.review {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
		background: var(--canvas);
	}

	.header {
		flex: none;
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 8px 12px;
		border-bottom: 1px solid var(--border);
	}

	.chip-wrap {
		position: relative;
	}

	.chip {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		padding: 7px 10px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--surface);
		color: var(--text);
		font: inherit;
		font-size: 12px;
		text-align: left;
		cursor: pointer;
	}

	.chip:hover,
	.chip.open {
		border-color: var(--border-strong);
	}

	.chip-label {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.picker {
		position: absolute;
		top: calc(100% + 6px);
		left: 0;
		right: 0;
		z-index: 40;
		display: flex;
		flex-direction: column;
		border: 1px solid var(--border-strong);
		border-radius: 8px;
		background: var(--menu);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
		overflow: hidden;
	}

	.picker-search {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 8px 10px;
		border-bottom: 1px solid var(--border);
		color: var(--text-tertiary);
	}

	.picker-search input {
		flex: 1;
		min-width: 0;
		border: 0;
		background: none;
		color: var(--text);
		font: inherit;
		font-size: 12px;
		outline: 0;
	}

	.picker-list {
		max-height: 320px;
		overflow-y: auto;
		padding: 4px;
	}

	.picker-row {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		height: 30px;
		padding: 0 8px;
		border: none;
		border-radius: 4px;
		background: none;
		color: var(--text-secondary);
		font: inherit;
		font-size: 12px;
		text-align: left;
		cursor: pointer;
	}

	.picker-row:hover,
	.picker-row.picked {
		background: var(--overlay);
		color: var(--text);
	}

	.picker-label {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.picker-sha,
	.picker-empty,
	.more {
		color: var(--text-tertiary);
		font-family: var(--font-mono);
		font-size: 11px;
	}

	.picker-empty {
		padding: 8px;
	}

	.more {
		width: 100%;
		padding: 6px;
		border: none;
		background: none;
		cursor: pointer;
	}

	.counts {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 12px;
		color: var(--text-secondary);
	}

	.adds,
	.dels {
		font-family: var(--font-mono);
		font-size: 11px;
	}

	.adds {
		color: var(--success);
	}

	.dels {
		color: var(--danger);
	}

	.time {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		text-align: right;
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.list {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
	}

	.entry {
		width: 100%;
	}

	.row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		width: 100%;
		height: 34px;
		padding: 0 14px;
		border: none;
		background: none;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}

	.row:hover {
		background: var(--overlay);
	}

	.left,
	.right {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
	}

	.left {
		flex: 1;
	}

	.chevron {
		display: flex;
		flex: none;
		color: var(--text-tertiary);
	}

	.name-title {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12px;
		font-weight: 500;
		color: var(--text);
	}

	.dir {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-family: var(--font-mono);
		font-size: 10px;
		color: var(--text-tertiary);
	}

	.right .counts {
		min-width: 64px;
		justify-content: flex-end;
		gap: 8px;
	}

	.badge {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: center;
		width: 18px;
		height: 18px;
		border: 1px solid;
		border-radius: 4px;
		font-size: 10px;
		font-weight: 700;
	}

	.diff {
		overflow-x: auto;
		font-size: 11px;
		line-height: 18px;
	}

	.note {
		padding: 6px 14px;
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.note.danger {
		color: var(--danger);
	}

	.empty,
	.error {
		padding: 48px 16px;
		text-align: center;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.error {
		color: var(--danger);
	}

	:global(.diff div) {
		font-size: 11px;
	}
</style>
