<script lang="ts">
	import type { SidebarSection } from "$lib/index.ts";
	import GroupHeader from "../components/GroupHeader.svelte";
	import SidebarRow from "../components/SidebarRow.svelte";

	let {
		section,
		collapsed,
		activeId,
		ontoggle,
		onopen,
	}: {
		section: SidebarSection;
		collapsed: boolean;
		activeId?: string;
		ontoggle: () => void;
		onopen: (sessionId: string) => void;
	} = $props();
</script>

<GroupHeader label={section.label} count={section.rows.length} {collapsed} {ontoggle} />
{#if !collapsed}
	{#each section.rows as row (row.session.id)}
		<SidebarRow
			title={row.session.title}
			status={row.status}
			settled={section.kind === "settled"}
			pending={row.titlePending}
			draft={row.hasDraft}
			active={row.session.id === activeId}
			onclick={() => onopen(row.session.id)}
		/>
	{/each}
{/if}
