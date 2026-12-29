<script lang="ts">
	import type { RowStatus } from "$lib/shared/session-groups.ts";
	import { STATUS_LOOK } from "../utils/row-status.ts";

	let { status }: { status: RowStatus } = $props();

	const look = $derived(status === "quiet" ? undefined : STATUS_LOOK[status]);
</script>

<span class="slot" title={look?.label}>
	{#if look}
		<span class={["icon", look.spin && "spin"]} style:color={look.color}>
			<look.icon size={look.size} />
		</span>
	{/if}
</span>

<style>
	.slot {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 20px;
		height: 20px;
	}

	.icon {
		display: flex;
	}

	.spin {
		animation: spin 1s linear infinite;
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
