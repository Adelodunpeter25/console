<script lang="ts">
	import type { Layout } from "$lib/state/layout.ts";
	import type { WorkspaceTab } from "$lib/state/workspace.ts";
	import type { ServerHandle } from "$lib/index.ts";
	import EmptyState from "../components/EmptyState.svelte";
	import Chat from "./Chat.svelte";
	import ChangesPane from "./ChangesPane.svelte";
	import FileEditor from "./FileEditor.svelte";
	import FilesPane from "./FilesPane.svelte";

	let {
		tab,
		layout,
		handle,
		cwd,
		onopen,
		active = false,
	}: {
		tab: WorkspaceTab;
		layout: Layout;
		handle?: ServerHandle;
		cwd?: string;
		onopen?: (sessionId: string, cwd?: string) => void;
		active?: boolean;
	} = $props();

	const chat = $derived(tab.type === "chat" && handle ? handle.openChat(tab.sessionId) : undefined);
</script>

{#if tab.type === "chat"}
	{#if chat && handle}
		{#key chat.sessionId}
			<Chat {chat} {handle} {cwd} {onopen} {active} />
		{/key}
	{:else}
		<EmptyState title="No chat open" hint="Pick a chat from the sidebar or start a new one." />
	{/if}
{:else if handle && cwd}
	{#if tab.type === "fileTree"}
		<FilesPane {handle} {cwd} onopenfile={(path) => layout.openFile(path, cwd)} />
	{:else if tab.type === "file"}
		<FileEditor {handle} path={tab.path} />
	{:else}
		<ChangesPane {handle} {cwd} />
	{/if}
{:else if tab.type === "fileTree" || tab.type === "file"}
	<EmptyState title="Files" hint="No project on this server yet. Open a chat to create one." />
{:else}
	<EmptyState title="Changes" hint="No project on this server yet. Open a chat to create one." />
{/if}
