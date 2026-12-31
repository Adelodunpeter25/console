<script lang="ts">
	import type { ServerHandle } from "$lib/index.ts";
	import IconButton from "../components/IconButton.svelte";
	import InlineError from "../components/InlineError.svelte";

	/** One file open in an editor tab, as the desktop's File tab is. */
	let { handle, path }: { handle: ServerHandle; path: string } = $props();

	let content = $state("");
	let etag = $state<string>();
	let dirty = $state(false);
	let saving = $state(false);
	let error = $state<string>();
	let loaded = $state<string>();

	$effect(() => {
		const wanted = path;
		dirty = false;
		error = undefined;
		void handle.client.fs
			.read(wanted)
			.then(({ content: text, etag: mark }) => {
				if (path !== wanted) return;
				content = text;
				etag = mark;
				loaded = wanted;
			})
			.catch((caught) => {
				if (path !== wanted) return;
				loaded = wanted;
				error = caught instanceof Error ? caught.message : "Could not read the file.";
			});
	});

	async function save() {
		if (!dirty || saving) return;
		saving = true;
		error = undefined;
		try {
			const reply = await handle.client.fs.save(path, content, etag);
			etag = reply.etag;
			dirty = false;
		} catch (caught) {
			error = caught instanceof Error ? caught.message : "Could not save the file.";
		} finally {
			saving = false;
		}
	}

	async function download() {
		try {
			const bytes = await handle.client.fs.download(path);
			const link = document.createElement("a");
			link.href = URL.createObjectURL(new Blob([bytes as BlobPart]));
			link.download = path.split("/").pop() ?? "file";
			link.click();
			URL.revokeObjectURL(link.href);
		} catch {
			error = "Could not download the file.";
		}
	}
</script>

<div class="editor">
	<div class="bar">
		<span class="path" title={path}>{path}</span>
		{#if dirty}<span class="dirty">unsaved</span>{/if}
		<IconButton icon="download" label="Download" onclick={download} />
		<button class="save" onclick={save} disabled={!dirty || saving}>{saving ? "Saving…" : "Save"}</button>
	</div>
	{#if error}
		<div class="notice"><InlineError>{error}</InlineError></div>
	{/if}
	{#if loaded === path}
		<textarea
			bind:value={content}
			spellcheck="false"
			oninput={() => (dirty = true)}
			onkeydown={(event) => {
				if ((event.metaKey || event.ctrlKey) && event.key === "s") {
					event.preventDefault();
					void save();
				}
			}}
		></textarea>
	{/if}
</div>

<style>
	.editor {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-height: 0;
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

	textarea {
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
		line-height: 1.5;
	}
</style>
