<script lang="ts">
	let { percent, tone = "normal" }: { percent: number; tone?: "normal" | "warning" | "danger" } = $props();

	const fraction = $derived.by(() => {
		const value = Math.min(Math.max(percent / 100, 0), 1);
		return value > 0 ? Math.max(value, 0.015) : 0;
	});
</script>

<div class="track"><div class={["fill", tone]} style:width="{fraction * 100}%"></div></div>

<style>
	.track {
		height: 3px;
		border-radius: 999px;
		background: var(--overlay-strong);
	}

	.fill {
		height: 100%;
		border-radius: 999px;
		background: var(--gauge);
	}

	.warning {
		background: var(--warning);
	}

	.danger {
		background: var(--danger);
	}
</style>
