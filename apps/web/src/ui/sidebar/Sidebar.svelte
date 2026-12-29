<script lang="ts">
	import { ChevronDown, ListFilter, PanelLeft, Search, SquarePen, X } from "@lucide/svelte";
	import type { ServerEntry, SidebarModel } from "$lib/index.ts";
	import type { Sessions } from "$lib/index.ts";
	import BrandMark from "../components/BrandMark.svelte";
	import DropdownMenu, { type Choice } from "../components/DropdownMenu.svelte";
	import IconButton from "../components/IconButton.svelte";
	import type { createToggles } from "../utils/toggles.svelte.ts";
	import AccountFooter from "./AccountFooter.svelte";
	import ServerSwitcher from "./ServerSwitcher.svelte";
	import SessionSection from "./SessionSection.svelte";
	import SidebarSkeleton from "./SidebarSkeleton.svelte";

	let {
		servers,
		serverId,
		model,
		sessions,
		activeId,
		toggles,
		account,
		onselectserver,
		onopen,
		onnew,
		onhide,
		ondeleted,
		onsignout,
	}: {
		servers: readonly ServerEntry[];
		serverId?: string;
		model?: SidebarModel;
		sessions?: Sessions;
		activeId?: string;
		toggles: ReturnType<typeof createToggles>;
		account: { name: string; email: string };
		onselectserver: (id: string) => void;
		onopen: (sessionId: string) => void;
		/** A project's plus passes its id; the top button passes nothing. */
		onnew: (projectId?: string) => void;
		onhide: () => void;
		ondeleted: (sessionId: string) => void;
		onsignout: () => void;
	} = $props();

	const NO_PROJECT = "none";

	let searching = $state(false);
	let query = $state("");
	/** Project ids the list is narrowed to; "none" stands for chats without a project. */
	let only = $state<string[]>([]);
	let field = $state<HTMLInputElement>();

	const server = $derived(servers.find(({ id }) => id === serverId));
	const isSearching = $derived(searching && query.trim() !== "");

	const shown = $derived.by(() => {
		if (!model) return undefined;
		const base = isSearching && sessions ? sessions.search(query) : model;
		if (!only.length) return base;
		const keeps = (key: string) => key.startsWith("project:") && only.includes(key.slice(8));
		return { ...base, sections: base.sections.filter((section) => section.kind !== "project" || keeps(section.key)) };
	});
	const rows = $derived((shown?.sections ?? []).flatMap((section) => section.rows));

	const projectChoices = $derived<Choice[]>([
		{ value: "", label: "All projects" },
		...(model?.sections.some((s) => s.key === `project:${NO_PROJECT}`) ? [{ value: NO_PROJECT, label: "General" }] : []),
		...(model?.projects ?? []).map(({ id, name }) => ({ value: id, label: name })),
	]);

	function filterBy(value: string) {
		if (!value) only = [];
		else only = only.includes(value) ? only.filter((id) => id !== value) : [...only, value];
	}

	function startSearch() {
		searching = true;
		requestAnimationFrame(() => field?.focus());
	}

	function stopSearch() {
		searching = false;
		query = "";
	}

	// Ctrl or Cmd+F opens the search, as on the desktop.
	$effect(() => {
		const onKey = (event: KeyboardEvent) => {
			if ((event.metaKey || event.ctrlKey) && !event.shiftKey && event.key.toLowerCase() === "f") {
				event.preventDefault();
				startSearch();
			}
		};
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	});
</script>

<aside class="sidebar">
	<div class="top">
		<BrandMark size={22} />
		<span class="brand">Console</span>
		<span class="spacer"></span>
		<IconButton icon={PanelLeft} label="Hide sidebar" onclick={onhide} />
	</div>

	<ServerSwitcher {servers} selectedId={serverId} onselect={onselectserver} />

	<div class="actions">
		{#if searching}
			<div class="finder">
				<Search size={16} />
				<input
					bind:this={field}
					bind:value={query}
					placeholder="Search"
					aria-label="Search chats"
					onkeydown={(event) => event.key === "Escape" && stopSearch()}
				/>
				<button type="button" class="clear" aria-label={query ? "Clear search" : "Close search"} title={query ? "Clear search" : "Close search (Esc)"} onclick={stopSearch}><X size={12} /></button>
			</div>
		{:else}
			<button type="button" class="search" onclick={startSearch}><Search size={16} /><span>Search</span></button>
			{#if (model?.projects.length ?? 0) > 0 || only.length}
				<DropdownMenu side="bottom" heading="Project" choices={projectChoices} selected={only.length === 1 ? only[0] : ""} onchoose={filterBy}>
					{#snippet trigger()}
						<span class={["filter", only.length && "counted"]} title="Filter">
							<ListFilter size={16} />
							{#if only.length}<span class="count">{only.length}</span>{/if}
						</span>
					{/snippet}
				</DropdownMenu>
			{/if}
			<IconButton icon={SquarePen} label="New chat" onclick={() => onnew()} />
		{/if}
	</div>

	<nav class="list" aria-label="Chats">
		{#if !server}
			<p class="note">{servers.length ? "Pick a server." : "No servers on this account yet."}</p>
		{:else if server.status === "noAddress"}
			<p class="note">This server has no web address. Upgrade it and keep it running.</p>
		{:else if !model || model.loading || !shown}
			<SidebarSkeleton />
		{:else if isSearching}
			<div class="results">Search Results</div>
			{#if rows.length === 0}
				<p class="note">No matching sessions</p>
			{:else if sessions}
				{#each shown.sections as section (section.key)}
					<SessionSection
						section={{ ...section, label: "" }}
						collapsed={false}
						{activeId}
						{sessions}
						flat
						ontoggle={() => {}}
						{onopen}
						{onnew}
						{ondeleted}
					/>
				{/each}
			{/if}
		{:else if shown.sections.length === 0}
			<p class="note">{only.length ? "No chats in this project." : "No chats yet."}</p>
		{:else if sessions}
			<button type="button" class="workspaces" aria-expanded={!toggles.isCollapsed("workspaces", false)} onclick={() => toggles.toggle("workspaces", false)}>
				<span class="wlabel">My workspaces</span>
				<span class={["chevron", toggles.isCollapsed("workspaces", false) && "folded"]}><ChevronDown size={13} /></span>
			</button>
			{#if !toggles.isCollapsed("workspaces", false)}
				{#each shown.sections as section (section.key)}
					<SessionSection
						{section}
						collapsed={toggles.isCollapsed(section.key, section.collapsed)}
						{activeId}
						{sessions}
						ontoggle={() => toggles.toggle(section.key, section.collapsed)}
						{onopen}
						{onnew}
						{ondeleted}
					/>
				{/each}
			{/if}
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
		align-items: center;
		gap: 4px;
		padding: 4px 0;
	}

	.search,
	.finder {
		display: flex;
		align-items: center;
		flex: 1;
		gap: 10px;
		min-width: 0;
		height: 32px;
		padding: 0 6px;
		border: 0;
		border-radius: 7px;
		background: transparent;
		font-size: 13px;
		color: var(--text-secondary);
	}

	.search {
		cursor: default;
	}

	.search:hover {
		background: var(--hover);
	}

	.finder input {
		flex: 1;
		min-width: 0;
		border: 0;
		outline: 0;
		background: transparent;
		font-size: 13px;
		color: var(--text);
	}

	.clear {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 18px;
		height: 18px;
		padding: 0;
		border: 0;
		border-radius: 4px;
		background: transparent;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	.clear:hover {
		background: var(--hover);
	}

	.filter {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 5px;
		min-width: 32px;
		height: 32px;
		border-radius: 7px;
		color: var(--text-secondary);
	}

	.filter:hover {
		background: var(--hover);
	}

	.counted {
		padding: 0 9px;
	}

	.count {
		font-size: 12px;
		font-weight: 600;
	}

	.list {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		margin-top: 4px;
	}

	.workspaces {
		display: flex;
		align-items: center;
		justify-content: space-between;
		width: 100%;
		height: 28px;
		margin-top: 6px;
		padding: 0 8px;
		border: 0;
		background: transparent;
		font-size: 12.5px;
		color: var(--text-tertiary);
		cursor: default;
	}

	.wlabel {
		font-weight: 600;
	}

	.chevron {
		display: flex;
		visibility: hidden;
	}

	.workspaces:hover .chevron {
		visibility: visible;
	}

	.folded {
		transform: rotate(-90deg);
	}

	.results {
		height: 28px;
		padding: 0 8px;
		font-size: 14.5px;
		font-weight: 600;
		line-height: 28px;
	}

	.note {
		margin: 12px 8px;
		font-size: 12.5px;
		line-height: 1.5;
		color: var(--text-tertiary);
	}
</style>
