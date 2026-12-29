<script lang="ts">
	import Skeleton from "../components/Skeleton.svelte";

	const groups = [
		{ title: "52%", rows: ["78%", "64%", "71%"] },
		{ title: "38%", rows: ["69%", "58%"] },
	];
</script>

<div class="skeleton" aria-hidden="true">
	{#each groups as group}
		<div class="header"><Skeleton width="14px" height={12} /><Skeleton width={group.title} height={14} /></div>
		{#each group.rows as width}
			<div class="row"><Skeleton width="20px" height={20} radius={10} /><Skeleton {width} height={13} /></div>
		{/each}
	{/each}
</div>

<style>
	.skeleton {
		display: flex;
		flex-direction: column;
	}

	.header,
	.row {
		display: flex;
		align-items: center;
		gap: 10px;
	}

	.header {
		height: 32px;
		margin-top: 4px;
		padding: 0 8px;
	}

	.row {
		min-height: 36px;
		padding: 6px;
	}
</style>
