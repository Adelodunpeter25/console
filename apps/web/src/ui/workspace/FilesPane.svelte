<script lang="ts">
	import type { FsEntry, ServerHandle } from "$lib/index.ts";
	import Icon from "../components/Icon.svelte";
	import FileIcon from "../components/FileIcon.svelte";
	import InlineError from "../components/InlineError.svelte";
	import ContextMenu, { type MenuEntry } from "../components/ContextMenu.svelte";
	import { aggregateGitBadges, badgeColor, badgeLabel, type GitBadge } from "../utils/git-badges.ts";
	import { untrack } from "svelte";

	let { handle, cwd, onopenfile }: { handle: ServerHandle; cwd: string; onopenfile?: (path: string) => void } = $props();

	type TreeNode = FsEntry & { children: TreeNode[] };

	let entries = $state<FsEntry[]>([]);
	let loading = $state(false);
	let error = $state<string>();
	let notice = $state<string>();
	/** Folders the user opened, per tab instance like the desktop keeps per tab. */
	let expanded = $state<Set<string>>(new Set());
	let selected = $state<string>();
	let badges = $state<Map<string, GitBadge>>(new Map());

	// Directories first, then case-insensitive alphabetical, as the desktop sorts.
	const compare = (a: FsEntry, b: FsEntry) =>
		a.isDir === b.isDir ? a.name.toLowerCase().localeCompare(b.name.toLowerCase()) : a.isDir ? -1 : 1;

	function build(list: FsEntry[]): TreeNode[] {
		if (list.length === 0) return [];
		const paths = new Set(list.map((entry) => entry.path));
		const byParent = new Map<string, FsEntry[]>();
		for (const entry of list) {
			const parent = entry.path.slice(0, entry.path.length - entry.name.length).replace(/\/$/, "");
			const siblings = byParent.get(parent) ?? [];
			siblings.push(entry);
			byParent.set(parent, siblings);
		}
		// A parent that the listing itself contains is one of its children's keys.
		const roots: FsEntry[] = list.filter((entry) => {
			const parent = entry.path.slice(0, entry.path.length - entry.name.length).replace(/\/$/, "");
			return !paths.has(parent);
		});
		const assemble = (entry: FsEntry): TreeNode => ({
			...entry,
			children: (byParent.get(entry.path) ?? []).sort(compare).map(assemble),
		});
		return roots.sort(compare).map(assemble);
	}

	let tree = $derived(build(entries));

	async function refresh() {
		loading = entries.length === 0;
		error = undefined;
		try {
			const [list, status] = await Promise.all([
				handle.client.fs.entries(cwd),
				handle.client.git.status(cwd).catch(() => undefined),
			]);
			entries = list;
			badges = status ? aggregateGitBadges(status.files) : new Map();
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not list the files.";
		} finally {
			loading = false;
		}
	}

	// The tree travels whole on every refresh, like the desktop's, but a build
	// or a busy agent must not turn into one download after another.
	$effect(() => {
		void cwd; // the tree re-lists when the project changes
		untrack(() => {
			entries = [];
			expanded = new Set();
			selected = undefined;
			void refresh();
		});
		const timer = setInterval(() => void refresh(), 3_000);
		return () => clearInterval(timer);
	});

	function toggle(path: string) {
		const next = new Set(expanded);
		if (!next.delete(path)) next.add(path);
		expanded = next;
	}

	async function download(path: string) {
		try {
			const bytes = await handle.client.fs.download(path);
			const link = document.createElement("a");
			link.href = URL.createObjectURL(new Blob([bytes as BlobPart]));
			link.download = path.split("/").pop() ?? "file";
			link.click();
			URL.revokeObjectURL(link.href);
		} catch {
			notice = "Could not download the file.";
		}
	}

	async function remove(path: string, isDir: boolean) {
		try {
			await (isDir ? handle.client.fs.deleteDir(path) : handle.client.fs.deleteFile(path));
			void refresh();
		} catch {
			notice = "Could not delete it.";
		}
	}

	function menu(node: TreeNode): MenuEntry[] {
		return [
			{ label: "Open in editor", icon: "document", onselect: () => onopenfile?.(node.path) },
			{ label: "Download", icon: "download", onselect: () => void download(node.path) },
			"separator",
			{
				label: "Delete",
				icon: "trash-bin-minimalistic",
				danger: true,
				onselect: () => void remove(node.path, node.isDir),
			},
		];
	}
</script>

<div class="tree">
	{#if error}
		<div class="notice"><InlineError>{error}</InlineError></div>
	{:else if loading}
		<div class="empty">Loading files…</div>
	{:else if tree.length === 0}
		<div class="empty">No files found</div>
	{:else}
		{#each tree as node (node.path)}
			{@render row(node, 0)}
		{/each}
	{/if}
</div>
{#if notice}
	<div class="footnote">{notice}</div>
{/if}

{#snippet row(node: TreeNode, depth: number)}
	<ContextMenu items={() => menu(node)}>
		<button
			type="button"
			class={["row", selected === node.path && "selected"]}
			style:padding-left="{8 + depth * 14}px"
			onclick={() => {
				if (node.isDir) toggle(node.path);
				else {
					selected = node.path;
					onopenfile?.(node.path);
				}
			}}
		>
			<span class="chevron">
				{#if node.isDir}<Icon name={expanded.has(node.path) ? "chevron-down" : "chevron-right"} size={12} />{/if}
			</span>
			{#if node.isDir}
				<Icon name={expanded.has(node.path) ? "folder-open" : "folder"} size={14} />
			{:else}
				<FileIcon path={node.path} iconKey={node.iconKey} size={14} />
			{/if}
			<span class="name" style:color={badges.get(node.path) ? badgeColor[badges.get(node.path)!] : undefined}>{node.name}</span>
			{#if badges.get(node.path)}
				<span class="badge" style:color={badgeColor[badges.get(node.path)!]}>{badgeLabel[badges.get(node.path)!]}</span>
			{/if}
		</button>
	</ContextMenu>
	{#if node.isDir && expanded.has(node.path)}
		{#each node.children as child (child.path)}
			{@render row(child, depth + 1)}
		{/each}
	{/if}
{/snippet}

<style>
	.tree {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 6px;
	}

	.notice {
		padding: 8px 12px;
	}

	.empty {
		display: flex;
		flex: 1;
		align-items: center;
		justify-content: center;
		padding: 24px;
		color: var(--text-tertiary);
		font-size: 12px;
	}

	.row {
		display: flex;
		align-items: center;
		gap: 6px;
		width: 100%;
		height: 26px;
		padding-right: 8px;
		border: none;
		border-radius: 4px;
		background: none;
		color: var(--text-secondary);
		font: inherit;
		font-size: 12px;
		text-align: left;
		cursor: pointer;
	}

	.row:hover {
		background: var(--overlay);
	}

	.row.selected {
		background: var(--overlay-strong);
		color: var(--text);
	}

	.chevron {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: center;
		width: 16px;
		color: var(--text-tertiary);
	}

	.name {
		flex: 1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.badge {
		flex: none;
		font-size: 11px;
		font-weight: 500;
	}

	.footnote {
		flex: none;
		padding: 8px 12px;
		color: var(--text-tertiary);
		font-size: 11px;
	}
</style>
