<script lang="ts">
	import type { GitFileChange, ServerHandle } from "$lib/index.ts";
	import DiffView from "../components/DiffView.svelte";
	import DropdownMenu from "../components/DropdownMenu.svelte";
	import IconButton from "../components/IconButton.svelte";
	import InlineError from "../components/InlineError.svelte";
	import Icon from "../components/Icon.svelte";
	import { fileIconUrl } from "../utils/file-icons.ts";
	import type { DiffRow } from "../utils/diff.ts";

	let { handle, cwd }: { handle: ServerHandle; cwd: string } = $props();

	type Commit = { sha: string; shortSha: string; subject: string; author: string; date: string };

	/** What the middle column lists: the working tree, or one commit's files. */
	let mode = $state<"worktree" | "history">("worktree");
	let branch = $state("");
	let isRepository = $state(true);
	let files = $state<readonly GitFileChange[]>([]);
	let commits = $state<readonly Commit[]>([]);
	let error = $state<string>();
	let loading = $state(false);
	/** The file whose diff fills the right column, or the commit being inspected. */
	let selected = $state<string>();
	let selectedCommit = $state<Commit>();
	let diff = $state<readonly DiffRow[]>([]);
	let diffPath = $state<string>();
	let branches = $state<{ name: string; current: boolean }[]>([]);

	async function refresh() {
		loading = true;
		error = undefined;
		try {
			const status = await handle.client.git.status(cwd);
			isRepository = status.isRepository;
			branch = status.branch;
			files = status.files;
			void handle.client.git.branches(cwd).then((reply) => {
				if (reply.isRepository) branches = reply.branches.filter(({ remote }) => !remote);
			});
			if (mode === "history" && !selectedCommit) await loadHistory();
			if (selected && !status.files.some(({ path }) => path === selected)) {
				selected = undefined;
				diff = [];
				diffPath = undefined;
			}
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the repository.";
		} finally {
			loading = false;
		}
	}

	async function loadHistory() {
		try {
			const page = await handle.client.git.commits(cwd, { limit: 50 });
			commits = page.commits;
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the history.";
		}
	}

	async function showDiff(path: string) {
		selectedCommit = undefined;
		selected = path;
		diffPath = path;
		try {
			diff = await handle.client.git.diff(cwd, { file: path });
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the diff.";
		}
	}

	async function showCommit(commit: Commit) {
		selectedCommit = commit;
		selected = undefined;
		diffPath = undefined;
		try {
			const [page, touched] = await Promise.all([
				handle.client.git.commits(cwd, { limit: 50 }),
				handle.client.git.commitFiles(cwd, commit.sha),
			]);
			commits = page.commits;
			files = touched;
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the commit.";
		}
	}

	async function showCommitDiff(path: string) {
		if (!selectedCommit) return;
		selected = path;
		diffPath = path;
		try {
			diff = await handle.client.git.diff(cwd, { file: path, commit: selectedCommit.sha });
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the diff.";
		}
	}

	async function chooseBranch(branch: string) {
		error = undefined;
		try {
			await handle.client.git.checkout(cwd, branch);
			await refresh();
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not switch the branch.";
		}
	}

	$effect(() => {
		const path = cwd;
		mode = "worktree";
		selected = undefined;
		selectedCommit = undefined;
		diff = [];
		diffPath = undefined;
		commits = [];
		void refresh();
	});
</script>

<div class="changes">
	<div class="bar">
		<button class={{ active: mode === "worktree" }} onclick={() => (mode = "worktree")}>Working tree</button>
		<button class={{ active: mode === "history" }} onclick={() => { mode = "history"; if (!commits.length) void loadHistory(); }}>History</button>
		{#if branch && branches.length > 1}
			<DropdownMenu
				choices={branches.map(({ name }) => ({ value: name, label: name }))}
				selected={branch}
				onchoose={chooseBranch}
				heading="Branch"
				side="bottom"
			>
				{#snippet trigger()}
					<button class="branch">
						<Icon name="git-branch" size={12} /> {branch} <Icon name="chevron-down" size={11} />
					</button>
				{/snippet}
			</DropdownMenu>
		{:else if branch}
			<span class="branch"><Icon name="git-branch" size={12} /> {branch}</span>
		{/if}
		<IconButton icon="refresh" label="Refresh" onclick={refresh} />
	</div>
	{#if error}
		<div class="notice"><InlineError>{error}</InlineError></div>
	{/if}
	{#if !isRepository}
		<span class="empty">Not a git repository.</span>
	{:else}
		<div class="split">
			<div class="side">
				{#if mode === "worktree"}
					{#each files as file (file.staged ? `s:${file.path}` : file.path)}
						<button class={["row", { picked: selected === file.path }]} onclick={() => showDiff(file.path)}>
							<img class="icon" src={fileIconUrl(file.path)} alt="" width={14} height={14} draggable="false" />
							<span class="name" title={file.path}>{file.path.split("/").pop()}</span>
							{#if file.staged}<span class="tag">staged</span>{/if}
							<span class="badge {file.status}">{file.status}</span>
						</button>
					{:else}
						{#if !loading}<span class="empty">No changes. The tree is clean.</span>{/if}
					{/each}
				{:else}
					{#each commits as commit (commit.sha)}
						<button class={["row", { picked: selectedCommit?.sha === commit.sha }]} onclick={() => showCommit(commit)}>
							<span class="name" title={commit.subject}>{commit.subject}</span>
							<span class="sha">{commit.shortSha}</span>
						</button>
					{/each}
				{/if}
			</div>
			<div class="detail">
				{#if selectedCommit}
					<div class="commit">
						<span class="subject">{selectedCommit.subject}</span>
						<span class="meta">{selectedCommit.author} · {selectedCommit.date} · {selectedCommit.shortSha}</span>
					</div>
					{#each files as file (file.path)}
						<button class={["row", "file", { picked: selected === file.path }]} onclick={() => showCommitDiff(file.path)}>
							<span class="name">{file.path}</span>
							<span class="badge {file.status}">{file.status}</span>
						</button>
					{/each}
				{:else if diffPath}
					<div class="commit"><span class="subject">{diffPath}</span></div>
					<DiffView rows={diff} maxHeight={10_000} />
				{:else}
					<span class="empty">Pick a file to read its diff.</span>
				{/if}
			</div>
		</div>
	{/if}
</div>

<style>
	.changes {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-height: 0;
		overflow: hidden;
	}

	.bar {
		display: flex;
		flex: none;
		align-items: center;
		gap: 2px;
		padding: 6px 12px;
		border-bottom: 1px solid var(--border);
	}

	.bar button {
		padding: 5px 10px;
		border: none;
		border-radius: 8px;
		background: none;
		color: var(--text-tertiary);
		font: inherit;
		font-size: 12.5px;
		cursor: pointer;
	}

	.bar button:hover {
		background: var(--hover);
		color: var(--text-secondary);
	}

	.bar button.active {
		color: var(--text);
	}

	.branch {
		display: flex;
		align-items: center;
		gap: 5px;
		margin-left: auto;
		border: none;
		background: none;
		color: var(--text-tertiary);
		font: inherit;
		font-size: 12px;
		cursor: pointer;
	}

	.notice {
		flex: none;
		padding: 8px 12px 0;
	}

	.split {
		display: flex;
		flex: 1;
		min-height: 0;
	}

	.side {
		display: flex;
		flex: none;
		flex-direction: column;
		width: 260px;
		overflow: auto;
		border-right: 1px solid var(--border);
		padding: 4px 6px 12px;
	}

	.detail {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-width: 0;
		overflow: auto;
		padding: 10px 14px;
	}

	.row {
		display: flex;
		flex: none;
		align-items: center;
		gap: 8px;
		width: 100%;
		padding: 6px 8px;
		border: none;
		border-radius: 8px;
		background: none;
		color: var(--text);
		font: inherit;
		font-size: 12.5px;
		text-align: left;
		cursor: pointer;
	}

	.row:hover {
		background: var(--hover);
	}

	.row.picked {
		background: var(--overlay-strong);
	}

	.row.file {
		width: auto;
	}

	.icon {
		flex: none;
	}

	.name {
		flex: 1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.sha {
		flex: none;
		color: var(--text-tertiary);
		font-family: var(--font-mono);
		font-size: 11px;
	}

	.tag {
		flex: none;
		color: var(--text-tertiary);
		font-size: 10.5px;
	}

	.badge {
		flex: none;
		width: 16px;
		color: var(--text-tertiary);
		font-family: var(--font-mono);
		font-size: 11px;
		text-align: center;
	}

	.badge.M {
		color: var(--warning);
	}

	.badge.A,
	.badge.C {
		color: var(--success);
	}

	.badge.D {
		color: var(--danger);
	}

	.commit {
		display: flex;
		flex: none;
		flex-direction: column;
		gap: 2px;
		margin-bottom: 10px;
	}

	.subject {
		color: var(--text);
		font-size: 13px;
	}

	.meta {
		color: var(--text-tertiary);
		font-size: 11.5px;
	}

	.empty {
		display: block;
		padding: 24px;
		color: var(--text-tertiary);
		font-size: 12.5px;
	}
</style>
