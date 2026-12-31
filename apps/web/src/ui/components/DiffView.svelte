<script lang="ts">
	import type { DiffRow } from "../utils/diff.ts";
	import { escapeCode, highlighter, loadHighlighter, type Highlighter } from "../utils/highlighter.ts";

	let {
		rows,
		maxHeight = 320,
		lang,
	}: { rows: readonly DiffRow[]; maxHeight?: number; lang?: string } = $props();

	let syntax = $state.raw<Highlighter | undefined>(highlighter());

	$effect(() => {
		if (!lang || rows.length === 0 || syntax) return;
		void loadHighlighter().then((api) => (syntax = api));
	});

	const colored = $derived.by(() => {
		const api = lang ? syntax : undefined;
		return rows.map((row) => (api ? api.highlight(row.text, lang!) ?? escapeCode(row.text) : escapeCode(row.text)));
	});
</script>

<div class="diff" style:max-height="{maxHeight}px" role="table">
	{#each rows as row, index (index)}
		<div class={["row", row.kind]} role="row">
			<span class="no">{row.kind === "added" ? "" : row.oldNo || ""}</span>
			<span class="no">{row.kind === "removed" ? "" : row.newNo || ""}</span>
			<span class="sign">{row.kind === "added" ? "+" : row.kind === "removed" ? "-" : ""}</span>
			<span class="text">{@html colored[index]}</span>
		</div>
	{/each}
</div>

<style>
	.diff {
		overflow: auto;
		font-family: var(--font-mono);
		font-size: 11.5px;
		line-height: 1.55;
	}

	.row {
		display: flex;
		min-width: max-content;
	}

	.no {
		flex: none;
		width: 36px;
		padding-right: 8px;
		text-align: right;
		color: var(--text-ghost);
		user-select: none;
	}

	.sign {
		flex: none;
		width: 14px;
		text-align: center;
		user-select: none;
	}

	.text {
		white-space: pre;
	}

	.added {
		background: rgba(98, 201, 135, 0.12);
	}

	.removed {
		background: rgba(226, 114, 106, 0.12);
	}
</style>
