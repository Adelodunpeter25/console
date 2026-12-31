<script lang="ts">
	import type { DirEntry, ServerHandle } from "$lib/index.ts";
	import FileIcon from "../components/FileIcon.svelte";
	import IconButton from "../components/IconButton.svelte";
	import InlineError from "../components/InlineError.svelte";
	import { pathFocus } from "./focus-path.svelte.ts";

	/** A size to read: bytes under a kilobyte, then the usual units. */
	const bytes = (size: number) =>
		size < 1024
			? `${size} B`
			: size < 1024 ** 2
				? `${(size / 1024).toFixed(1)} KB`
				: size < 1024 ** 3
					? `${(size / 1024 ** 2).toFixed(1)} MB`
					: `${(size / 1024 ** 3).toFixed(1)} GB`;

	let { handle, cwd, initialPath, active = false }: { handle: ServerHandle; cwd: string; initialPath?: string; active?: boolean } = $props();

	type Listing = { path: string; parent?: string; entries: DirEntry[] };

	let listing = $state<Listing>();
	let error = $state<string>();
	let loading = $state(false);
	let hidden = $state(false);
	/** The text file open in the editor, if any. */
	let open = $state<{ path: string; content: string; etag?: string; dirty: boolean }>();
	let saving = $state(false);
	let notice = $state<string>();
	/** The path bar's draft, edited before Enter browses to it. */
	let draft = $state("");
	let pathInput = $state<HTMLInputElement>();

		// mod+L focuses the path bar, as the desktop binds for its browser omnibox.
	$effect(() => {
		const requested = pathFocus.requested;
		if (requested > 0 && active && !open) pathInput?.focus();
	});

	const shown = $derived(
		(listing?.entries ?? [])
			.filter((entry) => hidden || !entry.isHidden)
			.sort((a, b) => (a.isDir === b.isDir ? a.name.localeCompare(b.name) : a.isDir ? -1 : 1)),
	);

	async function browse(path: string, showHidden: boolean) {
		loading = true;
		error = undefined;
		try {
			listing = await handle.client.fs.browse(path, { hidden: showHidden });
			draft = listing.path;
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not list the directory.";
		} finally {
			loading = false;
		}
	}

	async function openFile(entry: DirEntry) {
		if (entry.isDir) {
			open = undefined;
			await browse(entry.path, hidden);
			return;
		}
		if (entry.previewKind && entry.previewKind !== "text") {
			notice = `Only text files open here. Use download for ${entry.name}.`;
			return;
		}
		loading = true;
		error = undefined;
		try {
			const { content, etag } = await handle.client.fs.read(entry.path);
			open = { path: entry.path, content, etag, dirty: false };
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not read the file.";
		} finally {
			loading = false;
		}
	}

	async function save() {
		if (!open || saving) return;
		saving = true;
		notice = undefined;
		try {
			const { etag } = await handle.client.fs.save(open.path, open.content, open.etag);
			open = { ...open, etag, dirty: false };
		} catch (caught) {
			notice = caught instanceof Error ? caught.message : "Could not save the file.";
		} finally {
			saving = false;
		}
	}

	async function toggleHidden() {
		hidden = !hidden;
	}

	async function download() {
		if (!open) return;
		try {
			const bytes = await handle.client.fs.download(open.path);
			const link = document.createElement("a");
			link.href = URL.createObjectURL(new Blob([bytes as BlobPart]));
			link.download = open.path.split("/").pop() ?? "file";
			link.click();
			URL.revokeObjectURL(link.href);
		} catch {
			notice = "Could not download the file.";
		}
	}

	// A new project or a hidden-files change lists again; the editor does not carry over.
	$effect(() => {
		const path = cwd;
		const showHidden = hidden;
		open = undefined;
		void browse(path, showHidden);
	});

	// A file tab opens straight onto its file, as the desktop's editor does.
	$effect(() => {
		if (!initialPath || open) return;
		open = { path: initialPath, content: "", dirty: true };
		void handle.client.fs
			.read(initialPath)
			.then(({ content, etag }) => {
				if (open?.path === initialPath) open = { path: initialPath, content, etag, dirty: false };
			})
			.catch(() => undefined);
	});
</script>

<div class="files">
	<div class="bar">
		{#if open}
			<IconButton icon="arrow-left" label="Back to the directory" onclick={() => (open = undefined)} />
			<span class="path" title={open.path}>{open.path}</span>
			{#if open.dirty}<span class="dirty">unsaved</span>{/if}
			<IconButton icon="download" label="Download" onclick={download} />
			<button class="save" onclick={save} disabled={!open.dirty || saving}>{saving ? "Saving…" : "Save"}</button>
		{:else}
			<IconButton
				icon="alt-arrow-left"
				label="Up one directory"
				onclick={() => listing?.parent && browse(listing.parent, hidden)}
			/>
			<input
				bind:this={pathInput}
				bind:value={draft}
				class="path"
				spellcheck="false"
				onkeydown={(event) => {
					if (event.key === "Enter") {
						event.preventDefault();
						if (draft.trim()) void browse(draft.trim(), hidden);
					} else if (event.key === "Escape") {
						draft = listing?.path ?? cwd;
						event.currentTarget.blur();
					}
				}}
			/>
			<IconButton icon="eye" label={hidden ? "Hide dotfiles" : "Show dotfiles"} onclick={toggleHidden} />
			<IconButton icon="refresh" label="Refresh" onclick={() => browse(listing?.path ?? cwd, hidden)} />
		{/if}
	</div>
	{#if error}
		<div class="notice"><InlineError>{error}</InlineError></div>
	{/if}
	{#if notice}
		<div class="notice"><InlineError>{notice}</InlineError></div>
	{/if}
	{#if open}
		<textarea
			class="editor"
			spellcheck="false"
			bind:value={open.content}
			oninput={() => (open = { ...open!, dirty: true })}
			onkeydown={(event) => {
				if ((event.metaKey || event.ctrlKey) && event.key === "s") {
					event.preventDefault();
					void save();
				}
			}}
		></textarea>
	{:else}
		<div class="list">
			{#if loading && !listing}
				<span class="empty">Loading…</span>
			{:else if shown.length === 0}
				<span class="empty">Empty directory.</span>
			{/if}
			{#each shown as entry (entry.path)}
				<button class="row" onclick={() => openFile(entry)}>
					<FileIcon path={entry.path} iconKey={entry.iconKey} />
					<span class="name">{entry.name}</span>
					{#if entry.size !== undefined}<span class="size">{bytes(entry.size)}</span>{/if}
				</button>
			{/each}
		</div>
	{/if}
</div>

<style>
	.files {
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
		gap: 6px;
		padding: 6px 12px;
		border-bottom: 1px solid var(--border);
	}

	.path {
		flex: 1;
		min-width: 0;
		padding: 0;
		border: 0;
		background: none;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		direction: rtl;
		text-align: left;
		color: var(--text-secondary);
		font-size: 12px;
	}

	.dirty {
		flex: none;
		color: var(--warning);
		font-size: 11px;
	}

	.save {
		flex: none;
		padding: 4px 12px;
		border: none;
		border-radius: 8px;
		background: var(--accent);
		color: var(--on-accent);
		font: inherit;
		font-size: 12px;
		cursor: pointer;
	}

	.save:disabled {
		opacity: 0.4;
		cursor: default;
	}

	.notice {
		flex: none;
		padding: 8px 12px 0;
	}

	.list {
		flex: 1;
		min-height: 0;
		overflow: auto;
		padding: 4px 6px 12px;
	}

	.row {
		display: flex;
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

	.name {
		flex: 1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.size {
		flex: none;
		color: var(--text-tertiary);
		font-size: 11px;
	}

	.empty {
		display: block;
		padding: 24px;
		color: var(--text-tertiary);
		font-size: 12.5px;
	}

	.editor {
		flex: 1;
		min-height: 0;
		padding: 12px;
		border: none;
		outline: none;
		resize: none;
		background: var(--chat-canvas);
		color: var(--text);
		font-family: var(--font-mono);
		font-size: 12.5px;
		line-height: 1.55;
		tab-size: 4;
	}
</style>
