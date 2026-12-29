<script lang="ts">
	import { ringTone } from "$lib/shared/usage.ts";

	/** A 13px ring that fills clockwise from 12 o'clock over a faint track; a sliver stays for a nearly empty one. */
	let { percent, tone }: { percent?: number; tone?: "normal" | "warning" | "danger" } = $props();

	const SIZE = 13;
	const STROKE = 2.5;
	const R = (SIZE - STROKE) / 2;
	const CIRC = 2 * Math.PI * R;

	const fraction = $derived(percent === undefined ? 0 : Math.max(Math.min(percent / 100, 1), 0.05));
	const color = $derived.by(() => {
		const shown = tone ?? (percent === undefined ? "normal" : ringTone(percent));
		return shown === "danger" ? "var(--danger)" : shown === "warning" ? "var(--warning)" : "var(--gauge)";
	});
</script>

<svg width={SIZE} height={SIZE} viewBox="0 0 {SIZE} {SIZE}" aria-hidden="true">
	<circle cx={SIZE / 2} cy={SIZE / 2} r={R} fill="none" stroke="var(--border-strong)" stroke-width={STROKE} />
	{#if percent !== undefined}
		<circle cx={SIZE / 2} cy={SIZE / 2} r={R} fill="none" stroke={color} stroke-width={STROKE} stroke-linecap="round" stroke-dasharray="{fraction * CIRC} {CIRC}" transform="rotate(-90 {SIZE / 2} {SIZE / 2})" />
	{/if}
</svg>
