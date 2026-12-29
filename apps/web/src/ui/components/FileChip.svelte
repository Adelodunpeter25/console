<script lang="ts">
	import { File } from "@lucide/svelte";
	import { baseName } from "$lib/shared/path.ts";

	let { path, additions, deletions }: { path: string; additions: number; deletions: number } = $props();
</script>

<span class="chip" title={path}>
	<File size={13} />
	<span class="name">{baseName(path)}</span>
	{#if additions || deletions}
		<span class="added">+{additions}</span>
		<span class="removed">-{deletions}</span>
	{/if}
</span>

<style>
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		max-width: 100%;
		padding: 4px 9px;
		border: 1px solid var(--border);
		border-radius: 7px;
		background: var(--hover);
		font-size: 12px;
		color: var(--text-secondary);
	}

	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.added {
		color: var(--success);
		font-size: 11px;
		font-weight: 600;
	}

	.removed {
		color: var(--danger);
		font-size: 11px;
		font-weight: 600;
	}
</style>
