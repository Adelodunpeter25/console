<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import type { ServerEntry } from "$lib/index.ts";
	import StatusDot from "../components/StatusDot.svelte";
	import { SERVER_LOOK } from "../utils/server-status.ts";

	let {
		servers,
		selectedId,
		onselect,
	}: { servers: readonly ServerEntry[]; selectedId?: string; onselect: (id: string) => void } =
		$props();

	const selected = $derived(servers.find(({ id }) => id === selectedId));
</script>

<label class="switcher">
	<StatusDot
		color={selected ? SERVER_LOOK[selected.status].color : "var(--text-ghost)"}
		label={selected ? SERVER_LOOK[selected.status].label : undefined}
	/>
	<select value={selectedId} onchange={(event) => onselect(event.currentTarget.value)}>
		{#if !selected}<option value="" disabled selected>No server</option>{/if}
		{#each servers as server (server.id)}
			<option value={server.id}>{server.name || "Unnamed server"}</option>
		{/each}
	</select>
	<span class="chevron"><Icon name="chevrons-up-down" size={14} /></span>
</label>

<style>
	.switcher {
		position: relative;
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 7px 9px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--canvas);
		font-size: 12.5px;
		color: var(--text-secondary);
	}

	select {
		flex: 1;
		min-width: 0;
		padding: 0;
		border: 0;
		outline: 0;
		background: transparent;
		appearance: none;
		color: inherit;
		font: inherit;
		text-overflow: ellipsis;
	}

	.switcher:focus-within {
		border-color: var(--accent);
	}

	.chevron {
		display: flex;
		pointer-events: none;
		color: var(--text-tertiary);
	}
</style>
