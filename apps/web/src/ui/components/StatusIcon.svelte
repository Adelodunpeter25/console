<script lang="ts">
	import type { RowStatus } from "$lib/shared/session-groups.ts";
	import Icon from "./Icon.svelte";
	import { STATUS_LOOK } from "../utils/row-status.ts";

	let { status, settled = false }: { status: RowStatus; settled?: boolean } = $props();

	const look = $derived(status === "quiet" ? undefined : STATUS_LOOK[status]);
</script>

<span class="slot" title={look?.label ?? (settled ? "Settled" : "Idle")}>
	{#if look}
		<span class={["icon", look.spin && "spin"]} style:color={look.color}>
			<Icon name={look.icon} size={look.size} />
		</span>
	{:else}
		<span class="dot"></span>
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

	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-tertiary);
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
