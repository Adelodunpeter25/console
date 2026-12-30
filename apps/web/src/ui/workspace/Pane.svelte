<script lang="ts">
	import type { Layout, PaneView, Project, ServerHandle } from "$lib/index.ts";
	import DropdownMenu from "../components/DropdownMenu.svelte";
	import Icon from "../components/Icon.svelte";
	import EmptyState from "../components/EmptyState.svelte";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import Chat from "./Chat.svelte";
	import ChangesPane from "./ChangesPane.svelte";
	import FilesPane from "./FilesPane.svelte";
	import TerminalPane from "./TerminalPane.svelte";

	let {
		view,
		handle,
		projects,
		layout,
		chatCwd,
		onopen,
	}: {
		view?: PaneView;
		handle?: ServerHandle;
		projects: readonly Project[];
		layout: Layout;
		chatCwd?: string;
		onopen?: (sessionId: string, cwd?: string) => void;
	} = $props();

	const kind = $derived(view?.kind ?? "chat");
	const chat = $derived(view?.kind === "chat" && handle ? handle.openChat(view.sessionId) : undefined);
	const layoutState = useReadable(() => layout.state);
	const lastChatId = $derived(layoutState.current?.lastChatId);
	/** The directory the working surfaces act on: the chat's project, or the one picked. */
	const cwd = $derived(view?.cwd ?? chatCwd ?? projects[0]?.path);
	const cwdName = $derived(
		cwd ? (projects.find(({ path }) => path === cwd)?.name ?? cwd.split("/").filter(Boolean).pop() ?? cwd) : undefined,
	);
</script>

<div class="pane">
	<div class="strip">
		<div class="tabs">
			<button class={{ active: kind === "chat" }} onclick={() => lastChatId && layout.openChat(lastChatId)} disabled={!lastChatId || kind === "chat"}>
				<Icon name="chat-round-line" size={14} /> Chat
			</button>
			<button class={{ active: kind === "terminal" }} onclick={() => layout.openView("terminal", cwd)}>
				<Icon name="square-terminal" size={14} /> Terminal
			</button>
			<button class={{ active: kind === "files" }} onclick={() => layout.openView("files", cwd)}>
				<Icon name="folder" size={14} /> Files
			</button>
			<button class={{ active: kind === "changes" }} onclick={() => layout.openView("changes", cwd)}>
				<Icon name="changes" size={14} /> Changes
			</button>
		</div>
		{#if cwdName && projects.length > 0}
			<DropdownMenu
				choices={projects.map((project) => ({ value: project.path, label: project.name }))}
				selected={cwd}
				onchoose={(path) => layout.setCwd(path)}
				heading="Project"
				side="bottom"
			>
				{#snippet trigger()}
					<button class="project" type="button">
						<Icon name="box" size={13} /> {cwdName} <Icon name="chevron-down" size={12} />
					</button>
				{/snippet}
			</DropdownMenu>
		{/if}
	</div>
	<div class="body">
		{#if kind === "chat"}
			{#if chat && handle}
				{#key chat.sessionId}
					<Chat {chat} {handle} cwd={chatCwd} onopen={onopen} />
				{/key}
			{:else}
				<EmptyState title="No chat open" hint="Pick a chat from the sidebar to read it." />
			{/if}
		{:else if handle && cwd}
			{#if kind === "terminal"}
				{#key cwd}
					<TerminalPane shells={handle.terminals} {cwd} />
				{/key}
			{:else if kind === "files"}
				<FilesPane {handle} {cwd} />
			{:else}
				<ChangesPane {handle} {cwd} />
			{/if}
		{:else}
			<EmptyState title={kind[0].toUpperCase() + kind.slice(1)} hint="No project on this server yet. Open a chat to create one." />
		{/if}
	</div>
</div>

<style>
	.pane {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
		background: var(--chat-canvas);
	}

	.strip {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		padding: 0 10px;
		border-bottom: 1px solid var(--border);
		background: var(--canvas);
	}

	.tabs {
		display: flex;
		gap: 2px;
	}

	.tabs button {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 7px 10px;
		border: none;
		border-radius: 8px;
		background: none;
		color: var(--text-tertiary);
		font: inherit;
		font-size: 12.5px;
		cursor: pointer;
	}

	.tabs button:hover:not(:disabled) {
		color: var(--text-secondary);
		background: var(--hover);
	}

	.tabs button.active {
		color: var(--text);
	}

	.tabs button:disabled {
		cursor: default;
	}

	.project {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 4px 8px;
		border: none;
		border-radius: 8px;
		background: none;
		color: var(--text-secondary);
		font: inherit;
		font-size: 12px;
		cursor: pointer;
	}

	.project:hover {
		background: var(--hover);
		color: var(--text);
	}
</style>
