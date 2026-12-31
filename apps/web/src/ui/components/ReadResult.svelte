<script lang="ts">
	import DOMPurify from "dompurify";
	import { parseReadFileOutput } from "$lib/shared/tool.ts";
	import { highlighter, loadHighlighter, type Highlighter } from "../utils/highlighter.ts";

	/** What a read call returned: line numbers down the side and the code highlighted, as the desktop shows it. */
	let { raw, path }: { raw: string; path?: string } = $props();

	const ext = $derived(path?.split(".").at(-1)?.toLowerCase() ?? "");
	let loaded = $state.raw<Highlighter | undefined>(highlighter());

	$effect(() => {
		if (!loaded) void loadHighlighter().then((api) => (loaded = api));
	});

	const parts = $derived(parseReadFileOutput(raw));
	const html = $derived.by(() => {
		const colored = loaded?.highlight(parts.code, ext);
		return colored === undefined ? undefined : DOMPurify.sanitize(colored);
	});
</script>

<div class="read">
	<pre class="numbers" aria-hidden="true">{parts.numbers}</pre>
	{#if html}<pre class="code"><code>{@html html}</code></pre>{:else}<pre class="code"><code>{parts.code}</code></pre>{/if}
</div>

<style>
	.read {
		display: flex;
		gap: 10px;
		max-height: 240px;
		overflow: auto;
		padding: 6px 8px;
		border-radius: 5px;
		background: var(--inset);
		font-family: var(--font-mono);
		font-size: 12px;
		line-height: 17px;
	}

	.numbers,
	.code {
		margin: 0;
		font: inherit;
	}

	.numbers {
		flex: none;
		text-align: right;
		color: var(--text-ghost);
		user-select: none;
	}

	.code {
		flex: 1;
		min-width: max-content;
		color: var(--text-tertiary);
	}
</style>
