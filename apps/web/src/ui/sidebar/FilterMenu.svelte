<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import { DropdownMenu } from "bits-ui";
	import type { ServerEntry } from "$lib/index.ts";
	import { SERVER_LOOK } from "../utils/server-status.ts";

	/**
	 * The sidebar's filter button and its menu, as the desktop has it: a Server row when there are several, and a
	 * Project row opening a searchable list whose rows toggle without closing it.
	 */
	let {
		servers,
		serverId,
		projects,
		hasGeneral,
		selected,
		generalKey,
		onserver,
		onproject,
	}: {
		servers: readonly ServerEntry[];
		serverId?: string;
		projects: readonly { id: string; name: string }[];
		/** Some chat has no project, so General is offered. */
		hasGeneral: boolean;
		/** The project ids the list is narrowed to. */
		selected: readonly string[];
		/** The id that stands for chats without a project. */
		generalKey: string;
		onserver: (id: string) => void;
		/** A project id to toggle, or nothing to clear the filter. */
		onproject: (id?: string) => void;
	} = $props();

	let find = $state("");

	const query = $derived(find.trim().toLowerCase());
	const server = $derived(servers.find(({ id }) => id === serverId));
	const visible = $derived(projects.filter(({ name }) => !query || name.toLowerCase().includes(query)));
	const projectValue = $derived.by(() => {
		if (selected.length === 0) return "All";
		if (selected.length > 1) return `${selected.length} projects`;
		const [only] = selected;
		return only === generalKey ? "General" : (projects.find(({ id }) => id === only)?.name ?? only);
	});
	const showProjects = $derived(projects.length > 0 || hasGeneral || selected.length > 0);

	/** A row that does its work and leaves the menu open, so more can be toggled. */
	const keep = (event: Event, work: () => void) => {
		event.preventDefault();
		work();
	};
</script>

<DropdownMenu.Root onOpenChange={(open) => !open && (find = "")}>
	<DropdownMenu.Trigger class="menu-trigger">
		<span class={["filter", selected.length && "counted"]} title="Filter">
			<Icon name="filter" size={16} />
			{#if selected.length}<span class="count">{selected.length}</span>{/if}
		</span>
	</DropdownMenu.Trigger>
	<DropdownMenu.Portal>
		<DropdownMenu.Content class="menu filter-menu" side="bottom" align="start" sideOffset={6} collisionPadding={8}>
			{#if servers.length > 1}
				<DropdownMenu.Sub>
					<DropdownMenu.SubTrigger class="item">
						<span class="glyph"><Icon name="server" size={14} /></span>
						<span class="label">Server</span>
						<span class="value">{server?.name || "Unnamed server"}</span>
						<Icon name="chevron-right" size={12} />
					</DropdownMenu.SubTrigger>
					<DropdownMenu.Portal>
						<DropdownMenu.SubContent class="menu filter-panel" collisionPadding={8} sideOffset={4}>
							{#each servers as entry (entry.id)}
								<DropdownMenu.Item class="item" onSelect={() => onserver(entry.id)}>
									<span class="dot" style:background={SERVER_LOOK[entry.status].color}></span>
									<span class="label">{entry.name || "Unnamed server"}{entry.status === "offline" ? " (unreachable)" : ""}</span>
									{#if entry.id === serverId}<span class="tick"><Icon name="check" size={13} /></span>{/if}
								</DropdownMenu.Item>
							{/each}
						</DropdownMenu.SubContent>
					</DropdownMenu.Portal>
				</DropdownMenu.Sub>
			{/if}
			{#if showProjects}
				<DropdownMenu.Sub>
					<DropdownMenu.SubTrigger class="item">
						<span class="glyph"><Icon name="folder" size={14} /></span>
						<span class="label">Project</span>
						<span class="value">{projectValue}</span>
						<Icon name="chevron-right" size={12} />
					</DropdownMenu.SubTrigger>
					<DropdownMenu.Portal>
						<DropdownMenu.SubContent class="menu filter-panel" collisionPadding={8} sideOffset={4}>
							<label class="find">
								<Icon name="search" size={13} />
								<input bind:value={find} placeholder="Search" aria-label="Search projects" onkeydown={(event) => event.stopPropagation()} />
							</label>
							<div class="list">
								<DropdownMenu.Item class="item" onSelect={() => onproject()}>
									<span class="label">All projects</span>
									{#if selected.length === 0}<span class="tick"><Icon name="check" size={13} /></span>{/if}
								</DropdownMenu.Item>
								{#if hasGeneral && (!query || "general".includes(query))}
									<DropdownMenu.Item class="item" closeOnSelect={false} onSelect={(event) => keep(event, () => onproject(generalKey))}>
										<span class="label">General</span>
										{#if selected.includes(generalKey)}<span class="tick"><Icon name="check" size={13} /></span>{/if}
									</DropdownMenu.Item>
								{/if}
								{#each visible as project (project.id)}
									<DropdownMenu.Item class="item" closeOnSelect={false} onSelect={(event) => keep(event, () => onproject(project.id))}>
										<span class="label">{project.name}</span>
										{#if selected.includes(project.id)}<span class="tick"><Icon name="check" size={13} /></span>{/if}
									</DropdownMenu.Item>
								{/each}
							</div>
						</DropdownMenu.SubContent>
					</DropdownMenu.Portal>
				</DropdownMenu.Sub>
			{/if}
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>

<style>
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

	:global(.filter-menu) {
		width: 230px;
	}

	:global(.filter-panel) {
		width: 230px;
	}

	.value {
		max-width: 90px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.dot {
		width: 6px;
		height: 6px;
		flex: none;
		border-radius: 50%;
	}

	.tick {
		display: flex;
		color: var(--accent);
	}

	.find {
		display: flex;
		align-items: center;
		gap: 6px;
		height: 28px;
		margin: 0 3px 6px;
		padding: 0 8px;
		border: 1px solid var(--border-strong);
		border-radius: 7px;
		background: var(--inset);
		color: var(--text-ghost);
	}

	.find input {
		flex: 1;
		min-width: 0;
		border: 0;
		outline: 0;
		background: transparent;
		font-size: 12.5px;
		color: var(--text);
		user-select: text;
	}

	.list {
		max-height: 220px;
		overflow-y: auto;
	}
</style>
