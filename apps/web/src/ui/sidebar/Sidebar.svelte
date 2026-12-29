<script lang="ts">
	import { PanelLeft, Search, SquarePen } from "@lucide/svelte";
	import type { ServerEntry, SidebarModel } from "$lib/index.ts";
	import BrandMark from "../components/BrandMark.svelte";
	import IconButton from "../components/IconButton.svelte";
	import type { createToggles } from "../utils/toggles.svelte.ts";
	import AccountFooter from "./AccountFooter.svelte";
	import ServerSwitcher from "./ServerSwitcher.svelte";
	import SessionSection from "./SessionSection.svelte";
	import SidebarAction from "./SidebarAction.svelte";
	import SidebarSkeleton from "./SidebarSkeleton.svelte";

	let {
		servers,
		serverId,
		model,
		activeId,
		toggles,
		account,
		onselectserver,
		onopen,
		onsignout,
	}: {
		servers: readonly ServerEntry[];
		serverId?: string;
		model?: SidebarModel;
		activeId?: string;
		toggles: ReturnType<typeof createToggles>;
		account: { name: string; email: string };
		onselectserver: (id: string) => void;
		onopen: (sessionId: string) => void;
		onsignout: () => void;
	} = $props();

	const server = $derived(servers.find(({ id }) => id === serverId));
</script>

<aside class="sidebar">
	<div class="top">
		<BrandMark size={22} />
		<span class="brand">Console</span>
		<span class="spacer"></span>
		<IconButton icon={PanelLeft} label="Hide sidebar" onclick={() => {}} />
	</div>

	<ServerSwitcher {servers} selectedId={serverId} onselect={onselectserver} />

	<div class="actions">
		<SidebarAction icon={SquarePen} label="New chat" shortcut="Ctrl N" />
		<SidebarAction icon={Search} label="Search chats" shortcut="Ctrl K" />
	</div>

	<nav class="list" aria-label="Chats">
		{#if !server}
			<p class="note">{servers.length ? "Pick a server." : "No servers on this account yet."}</p>
		{:else if server.status === "noAddress"}
			<p class="note">This server has no web address. Upgrade it and keep it running.</p>
		{:else if !model || model.loading}
			<SidebarSkeleton />
		{:else if model.sections.length === 0}
			<p class="note">No chats yet.</p>
		{:else}
			{#each model.sections as section (section.key)}
				<SessionSection
					{section}
					collapsed={toggles.isCollapsed(section.key, section.collapsed)}
					{activeId}
					ontoggle={() => toggles.toggle(section.key, section.collapsed)}
					{onopen}
				/>
			{/each}
		{/if}
	</nav>

	<AccountFooter name={account.name} email={account.email} {onsignout} />
</aside>

<style>
	.sidebar {
		display: flex;
		flex-direction: column;
		gap: 4px;
		width: 264px;
		height: 100vh;
		flex: none;
		padding: 12px 8px 8px;
		border-right: 1px solid var(--sidebar-border);
		background: var(--sidebar);
	}

	.top {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 2px 6px 8px;
	}

	.brand {
		font-size: 14px;
		font-weight: 650;
		letter-spacing: -0.01em;
	}

	.spacer {
		flex: 1;
	}

	.actions {
		display: flex;
		flex-direction: column;
		margin-top: 4px;
	}

	.list {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		margin-top: 8px;
	}

	.note {
		margin: 12px 8px;
		font-size: 12.5px;
		line-height: 1.5;
		color: var(--text-tertiary);
	}
</style>
