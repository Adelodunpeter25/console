<script lang="ts">
	import type { Project, ServerHandle } from "$lib/index.ts";
	import { tabId, tabTitle, type WorkspaceTab } from "$lib/state/workspace.ts";
	import DropdownMenu from "../components/DropdownMenu.svelte";
	import Icon from "../components/Icon.svelte";
	import FileIcon from "../components/FileIcon.svelte";
	import { startDrag, endDrag } from "./drag.svelte.ts";

	let {
		tabs,
		activeTabId,
		focused,
		projects,
		cwd,
		onselect,
		onclose,
		onnew,
		oncwd,
		onzoom,
		onclosepane,
	}: {
		tabs: readonly WorkspaceTab[];
		activeTabId: string | null;
		focused: boolean;
		projects: readonly Project[];
		cwd?: string;
		onselect: (tabId: string) => void;
		onclose: (tabId: string) => void;
		onnew: (kind: "chat" | "files" | "changes") => void;
		oncwd: (path: string) => void;
		onzoom?: () => void;
		onclosepane?: () => void;
	} = $props();

	const iconFor = (tab: WorkspaceTab) => {
		switch (tab.type) {
			case "chat":
				return "chat-round-line";
			case "fileTree":
				return "folder-open";
			case "changesReview":
				return "file-diff";
			case "file":
				return undefined;
		}
	};

	const items = [
		{ kind: "chat" as const, label: "Chat", icon: "chat-round-line", hint: "Ctrl+N" },
		{ kind: "files" as const, label: "Files", icon: "folder-open" },
		{ kind: "changes" as const, label: "Changes", icon: "file-diff" },
	];
</script>

<div class="strip" class:focused>
	<div class="tabs">
		{#each tabs as tab (tabId(tab))}
			{@const id = tabId(tab)}
			<button
				type="button"
				class={{ active: id === activeTabId }}
				draggable="true"
				onmousedown={(event) => {
					if (event.button === 0) onselect(id);
				}}
				ondblclick={() => onzoom?.()}
				ondragstart={(event) => {
					startDrag(tab);
					event.dataTransfer?.setData("text/plain", id);
					if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
				}}
				ondragend={endDrag}
				oncontextmenu={(event) => event.preventDefault()}
				title={tabTitle(tab)}
			>
				{#if tab.type === "file"}
					<FileIcon path={tab.path} size={13} />
				{:else}
					<Icon name={iconFor(tab)!} size={11} />
				{/if}
				<span class="title">{tabTitle(tab) || "Untitled"}</span>
				<span
					class="close"
					role="button"
					tabindex="-1"
					aria-label="Close tab"
					onmousedown={(event) => {
						event.stopPropagation();
						event.preventDefault();
						if (event.button === 0) onclose(id);
					}}
				>
					<Icon name="close" size={11} />
				</span>
			</button>
		{/each}
		<DropdownMenu
			choices={items.map((item) => ({
				value: item.kind,
				label: item.label,
				hint: item.hint,
			}))}
			onchoose={(kind) => onnew(kind as "chat" | "files" | "changes")}
			side="bottom"
		>
			{#snippet trigger()}
				<button type="button" class="plus" aria-label="New tab" title="New tab">
					<Icon name="add-circle" size={14} />
				</button>
			{/snippet}
		</DropdownMenu>
	</div>

	<div class="side">
		{#if projects.length > 0}
			<DropdownMenu
				choices={projects.map((project) => ({ value: project.path, label: project.name }))}
				selected={cwd}
				onchoose={oncwd}
				heading="Project"
				side="bottom"
			>
				{#snippet trigger()}
					<button type="button" class="project">
						<Icon name="box" size={13} /> {projects.find((project) => project.path === cwd)?.name ?? "Project"}
					</button>
				{/snippet}
			</DropdownMenu>
		{/if}
		{#if onclosepane}
			<button type="button" class="plus" aria-label="Close pane" title="Close pane" onclick={onclosepane}>
				<Icon name="close" size={13} />
			</button>
		{/if}
	</div>
</div>

<style>
	.strip {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		height: 38px;
		padding: 0 4px;
		border-bottom: 1px solid var(--border);
		background: var(--canvas);
	}

	.tabs {
		display: flex;
		align-items: center;
		gap: 2px;
		min-width: 0;
		overflow-x: auto;
		scrollbar-width: none;
	}

	.tabs::-webkit-scrollbar {
		display: none;
	}

	.tabs button {
		display: flex;
		flex: none;
		align-items: center;
		gap: 6px;
		height: 30px;
		padding: 0 10px;
		border: none;
		border-radius: 6px 6px 0 0;
		background: none;
		color: var(--text-tertiary);
		font: inherit;
		font-size: 12px;
		cursor: default;
		user-select: none;
	}

	.tabs button:hover {
		color: var(--text);
		background: var(--raised);
	}

	.tabs button.active {
		color: var(--text);
		background: var(--surface);
		font-weight: 500;
	}

	.focused .tabs button.active {
		box-shadow: inset 0 -2px 0 var(--accent);
	}

	.title {
		max-width: 140px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.close {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 16px;
		height: 16px;
		border-radius: 4px;
		color: var(--text-secondary);
		opacity: 0;
	}

	.tabs button:hover .close {
		opacity: 1;
	}

	.close:hover {
		background: var(--overlay);
	}

	.plus {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 22px;
		height: 22px;
		border: none;
		border-radius: 4px;
		background: none;
		color: var(--text-ghost);
		cursor: pointer;
	}

	.plus:hover {
		background: var(--overlay);
		color: var(--text-secondary);
	}

	.side {
		display: flex;
		align-items: center;
		gap: 4px;
		flex: none;
	}

	.project {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 4px 8px;
		border: none;
		border-radius: 6px;
		background: none;
		color: var(--text-tertiary);
		font: inherit;
		font-size: 12px;
		cursor: pointer;
	}

	.project:hover {
		background: var(--overlay);
		color: var(--text);
	}
</style>
