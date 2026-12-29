<script lang="ts">
	import { ArrowUp, LoaderCircle, Square } from "@lucide/svelte";

	let {
		mode,
		enabled,
		onsend,
		onstop,
	}: { mode: "ready" | "sending" | "running"; enabled: boolean; onsend: () => void; onstop: () => void } = $props();
</script>

{#if mode === "sending"}
	<span class="round neutral" aria-label="Sending"><span class="spin"><LoaderCircle size={14} /></span></span>
{:else}
	<span class="group">
		{#if mode === "running"}
			<button type="button" class="round neutral stop" aria-label="Stop" title="Stop" onclick={onstop}>
				<Square size={13} fill="currentColor" />
			</button>
		{/if}
		{#if mode === "ready" || enabled}
			<button
				type="button"
				class={["round", enabled ? "filled" : "neutral"]}
				aria-label={mode === "running" ? "Queue message" : "Send"}
				title={mode === "running" ? "Queue message" : "Send"}
				disabled={!enabled}
				onclick={onsend}
			>
				<ArrowUp size={15} />
			</button>
		{/if}
	</span>
{/if}

<style>
	.group {
		display: flex;
		gap: 6px;
	}

	.round {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 26px;
		height: 26px;
		padding: 0;
		border: 0;
		border-radius: 50%;
	}

	.neutral {
		background: var(--overlay-strong);
		color: var(--text-ghost);
	}

	.stop {
		color: var(--text);
		cursor: pointer;
	}

	.stop:hover {
		background: var(--danger-soft);
	}

	.filled {
		background: var(--inverse);
		color: var(--on-inverse);
		cursor: pointer;
	}

	.filled:hover {
		opacity: 0.9;
	}

	.spin {
		display: flex;
		animation: spin 1s linear infinite;
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
