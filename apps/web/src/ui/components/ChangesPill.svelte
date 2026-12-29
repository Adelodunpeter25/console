<script lang="ts">
	import type { ChangeSummary } from "$lib/shared/change-summary.ts";
	import { formatCompactCount } from "$lib/shared/format.ts";
	import Pill from "./Pill.svelte";

	let { summary }: { summary: ChangeSummary } = $props();

	// A ring split by lines added and removed, with a small gap; a share too small to see keeps a minimum arc.
	const GAP = 0.06;
	const MIN = 0.06;
	const R = 6.75;
	const CIRC = 2 * Math.PI * R;

	const arcs = $derived.by(() => {
		const total = summary.additions + summary.deletions;
		if (!total) return [];
		const parts = [summary.additions, summary.deletions].map((n) => (n ? Math.max(n / total, MIN) : 0));
		const used = parts.reduce((a, b) => a + b, 0);
		const gaps = parts.filter(Boolean).length > 1 ? GAP * 2 : 0;
		const scale = (1 - gaps) / used;
		let at = 0;
		return parts.flatMap((part, index) => {
			if (!part) return [];
			const length = part * scale;
			const arc = { start: at, length, color: index === 0 ? "var(--success)" : "var(--danger)" };
			at += length + (gaps ? GAP : 0);
			return [arc];
		});
	});

	const title = $derived(`${summary.files} file${summary.files === 1 ? "" : "s"} changed, +${summary.additions} -${summary.deletions}`);
</script>

<Pill {title}>
	<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" style="transform: rotate(-90deg)">
		{#each arcs as arc, index (index)}
			<circle cx="8" cy="8" r={R} fill="none" stroke={arc.color} stroke-width="2.5" stroke-linecap="round" stroke-dasharray="{arc.length * CIRC} {CIRC}" stroke-dashoffset={-arc.start * CIRC} />
		{/each}
	</svg>
	{#if summary.additions}<span class="add">+{formatCompactCount(summary.additions)}</span>{/if}
	{#if summary.deletions}<span class="del">-{formatCompactCount(summary.deletions)}</span>{/if}
</Pill>

<style>
	.add,
	.del {
		font-size: 12.5px;
		font-weight: 600;
	}

	.add {
		color: var(--success);
	}

	.del {
		color: var(--danger);
	}
</style>
