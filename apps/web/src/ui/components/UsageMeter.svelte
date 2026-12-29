<script lang="ts">
	import { Popover } from "bits-ui";
	import type { ChatController, ServerHandle, UsageReport } from "$lib/index.ts";
	import { contextTone, formatAmount } from "$lib/shared/usage.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import MeterBar from "./MeterBar.svelte";
	import UsageGauge from "./UsageGauge.svelte";

	let { chat, handle }: { chat: ChatController; handle: ServerHandle } = $props();

	const context = useReadable(() => chat.context);
	const settings = useReadable(() => chat.settings.value);

	let open = $state(false);
	let report = $state.raw<UsageReport>();
	let loading = $state(false);

	const snapshot = $derived(context.current);
	const provider = $derived(snapshot?.provider || settings.current?.model?.provider);
	const limits = $derived(report?.limits ?? []);
	// The ring shows context occupancy when it is known, else the first quota limit.
	const percent = $derived(snapshot ? snapshot.percentUsed : limits[0]?.usedPercent);
	const tone = $derived(snapshot ? ((snapshot.tone as "normal" | "warning" | "danger") || contextTone(snapshot.percentUsed, snapshot.thresholdRatio)) : limits[0]?.tone);

	const tokens = (n: number) => formatAmount(n, "tokens").replace("K", "k");

	$effect(() => {
		if (!open || !provider) return;
		let stale = false;
		loading = true;
		handle.client.usage.provider(provider).then(
			(next) => {
				if (!stale) (report = next, (loading = false));
			},
			() => {
				if (!stale) loading = false;
			},
		);
		return () => {
			stale = true;
		};
	});
</script>

<Popover.Root bind:open>
	<Popover.Trigger class={["meter", open && "open"]} aria-label="Usage" title="Usage">
		<UsageGauge {percent} {tone} />
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content class="usage-panel" side="top" align="end" sideOffset={6} collisionPadding={8}>
			<div class="section head">
				<strong>Context</strong>
				{#if snapshot}<span class="muted">{tokens(snapshot.usedTokens)}/{tokens(snapshot.contextWindow)}</span>{/if}
			</div>
			{#if snapshot}
				<MeterBar percent={snapshot.percentUsed} {tone} />
			{:else}
				<p class="note">Context usage unavailable.</p>
			{/if}
			<div class="limits">
				<strong>Usage Limits</strong>
				{#if loading && !report}
					<p class="note center">Loading usage data…</p>
				{:else if !report}
					<p class="note center">No quota limits reported for this provider.</p>
				{:else if limits.length === 0}
					<p class="note center">No active rate limit windows.</p>
				{:else}
					{#each limits as limit (limit.id)}
						<div class="limit">
							<div class="line">
								<span class="label">{limit.label}</span>
								{#if limit.resetLabel}<span class="reset">{limit.resetLabel}</span>{/if}
								<span class="value">{limit.valueLabel ?? `${Math.round(limit.usedPercent ?? 0)}%`}</span>
							</div>
							<MeterBar percent={limit.usedPercent ?? 0} tone={limit.tone} />
						</div>
					{/each}
				{/if}
			</div>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	:global(.meter) {
		display: flex;
		align-items: center;
		justify-content: center;
		height: 22px;
		padding: 0 6px;
		border: 0;
		border-radius: 5px;
		background: transparent;
		cursor: default;
	}

	:global(.meter:hover) {
		background: var(--hover);
	}

	:global(.meter.open) {
		background: var(--overlay-strong);
	}

	:global(.usage-panel) {
		z-index: 50;
		display: flex;
		width: 320px;
		flex-direction: column;
		gap: 12px;
		padding: 14px;
		border: 1px solid var(--border-strong);
		border-radius: 10px;
		background: var(--raised);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
		font-size: 12.5px;
		outline: 0;
	}

	strong {
		font-weight: 600;
		color: var(--text);
	}

	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}

	.muted {
		font-size: 12px;
		color: var(--text-secondary);
	}

	.limits {
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding-top: 8px;
		border-top: 1px solid var(--border);
	}

	.limit {
		display: flex;
		flex-direction: column;
		gap: 7px;
	}

	.line {
		display: flex;
		align-items: center;
		gap: 8px;
	}

	.label {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--text);
	}

	.reset {
		flex: none;
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.value {
		flex: none;
		font-size: 12px;
		color: var(--text-secondary);
	}

	.note {
		margin: 0;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.center {
		padding: 12px 0;
		text-align: center;
	}
</style>
