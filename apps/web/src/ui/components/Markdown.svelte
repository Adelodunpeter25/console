<script lang="ts">
	import { useChat } from "../utils/chat-context.ts";
	import { enhanceMarkdown } from "../utils/enhance-markdown.ts";
	import { highlighter, loadHighlighter } from "../utils/highlighter.ts";
	import { renderMarkdown } from "../utils/markdown.ts";

	let { text, streaming = false }: { text: string; streaming?: boolean } = $props();

	const chat = useChat();

	// Code shows plain until the highlighter has arrived, then the text is drawn again with colour.
	let colored = $state(!!highlighter());
	const html = $derived(render(text, streaming, colored));

	/** `colored` is only there to draw again once the highlighter has loaded. */
	function render(source: string, live: boolean, _colored: boolean) {
		return renderMarkdown(source, live);
	}

	$effect(() => {
		if (!colored && html.includes("<pre")) void loadHighlighter().then(() => (colored = true));
	});
</script>

{#key streaming ? "" : html}
	<div class="markdown" {@attach enhanceMarkdown(chat, !streaming)}>{@html html}</div>
{/key}

<style>
	.markdown {
		font-size: 14px;
		line-height: 1.65;
		color: #d6d6d6;
		overflow-wrap: anywhere;
	}

	.markdown :global(> :first-child) {
		margin-top: 0;
	}

	.markdown :global(> :last-child) {
		margin-bottom: 0;
	}

	.markdown :global(p),
	.markdown :global(ul),
	.markdown :global(ol),
	.markdown :global(pre),
	.markdown :global(blockquote),
	.markdown :global(table) {
		margin: 0 0 10px;
	}

	.markdown :global(ul),
	.markdown :global(ol) {
		padding-left: 22px;
	}

	.markdown :global(li) {
		margin: 0 0 4px;
	}

	.markdown :global(h1),
	.markdown :global(h2),
	.markdown :global(h3),
	.markdown :global(h4) {
		margin: 18px 0 8px;
		line-height: 1.3;
		color: var(--text);
		font-weight: 650;
	}

	.markdown :global(h1) {
		font-size: 20px;
	}

	.markdown :global(h2) {
		font-size: 17px;
	}

	.markdown :global(h3),
	.markdown :global(h4) {
		font-size: 15px;
	}

	.markdown :global(a) {
		color: var(--accent);
		text-decoration: none;
	}

	.markdown :global(a:hover) {
		text-decoration: underline;
	}

	.markdown :global(strong) {
		color: var(--text);
		font-weight: 650;
	}

	.markdown :global(blockquote) {
		padding-left: 12px;
		border-left: 2px solid var(--border);
		color: var(--text-secondary);
	}

	.markdown :global(hr) {
		margin: 16px 0;
		border: 0;
		border-top: 1px solid var(--border);
	}

	.markdown :global(code) {
		padding: 1px 5px;
		border-radius: 5px;
		background: var(--code-wash);
		color: var(--code);
		font-family: var(--font-mono);
		font-size: 12.5px;
	}

	.markdown :global(.code-block) {
		margin: 0 0 10px;
		overflow: hidden;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--inset);
	}

	.markdown :global(.code-head) {
		display: flex;
		align-items: center;
		height: 28px;
		padding: 0 2px 0 10px;
		border-bottom: 1px solid var(--border);
	}

	.markdown :global(.code-lang) {
		display: flex;
		flex: 1;
		min-width: 0;
		align-items: center;
		gap: 6px;
		font-size: 10px;
		line-height: 14px;
		font-weight: 500;
		color: var(--text-ghost);
	}

	.markdown :global(.code-lang-icon) {
		flex: none;
	}

	.markdown :global(.code-copy) {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: center;
		width: 24px;
		height: 24px;
		padding: 0;
		border: 0;
		border-radius: 5px;
		background: transparent;
		color: var(--text-ghost);
		cursor: default;
	}

	.markdown :global(.code-copy:hover) {
		background: var(--overlay);
	}

	.markdown :global(.code-mode) {
		height: 20px;
		margin-right: 4px;
		padding: 0 7px;
		border: 0;
		border-radius: 5px;
		background: transparent;
		color: var(--text-ghost);
		font-size: 10px;
		font-weight: 500;
		cursor: default;
	}

	.markdown :global(.code-mode:hover) {
		background: var(--overlay);
	}

	.markdown :global(pre) {
		overflow-x: auto;
		margin: 0;
		padding: 8px 10px;
	}

	.markdown :global(.code-preview) {
		padding: 8px 10px;
	}

	/* A preview shows rendered markdown and hides the source; the button swaps them. */
	.markdown :global(.code-block[data-mode="preview"] > pre),
	.markdown :global(.code-block[data-mode="source"] > .code-preview) {
		display: none;
	}

	.markdown :global(p + .code-block),
	.markdown :global(.code-block + p) {
		margin-top: 0;
	}

	.markdown :global(pre code) {
		padding: 0;
		background: none;
		color: #cfcfcf;
		line-height: 1.6;
	}

	.markdown :global(table) {
		border-collapse: collapse;
		font-size: 13px;
	}

	.markdown :global(th),
	.markdown :global(td) {
		padding: 6px 10px;
		border: 1px solid var(--border);
	}

	.markdown :global(th) {
		background: var(--raised);
		text-align: left;
	}

	.markdown :global(.file-chip) {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		color: var(--text);
		cursor: default;
	}

	.markdown :global(a.with-favicon) {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}

	.markdown :global(.favicon) {
		width: 13px;
		height: 13px;
		border-radius: 2px;
	}

	.markdown :global(.file-icon) {
		width: 13px;
		height: 13px;
	}

	.markdown :global(.media-slot) {
		margin: 0 0 10px;
	}

	.markdown :global(.missing) {
		color: var(--text-tertiary);
		font-size: 12px;
	}

	.markdown :global(img) {
		max-width: 100%;
		border-radius: 8px;
	}

	.markdown :global(.hljs-comment),
	.markdown :global(.hljs-quote) {
		color: #6f7680;
		font-style: italic;
	}

	.markdown :global(.hljs-keyword),
	.markdown :global(.hljs-selector-tag),
	.markdown :global(.hljs-literal),
	.markdown :global(.hljs-built_in) {
		color: #e2795b;
	}

	.markdown :global(.hljs-string),
	.markdown :global(.hljs-regexp),
	.markdown :global(.hljs-addition) {
		color: #9ad0a0;
	}

	.markdown :global(.hljs-number),
	.markdown :global(.hljs-symbol),
	.markdown :global(.hljs-attr),
	.markdown :global(.hljs-attribute) {
		color: #e0b36a;
	}

	.markdown :global(.hljs-title),
	.markdown :global(.hljs-function),
	.markdown :global(.hljs-type),
	.markdown :global(.hljs-class) {
		color: #8fb4e8;
	}

	.markdown :global(.hljs-deletion) {
		color: #e2726a;
	}
</style>
