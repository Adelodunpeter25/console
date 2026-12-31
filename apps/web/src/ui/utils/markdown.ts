import DOMPurify from "dompurify";
import { fileIconUrl } from "./file-icons.ts";
import { iconUrl } from "./icon-urls.ts";
import { highlighter } from "./highlighter.ts";
import { languageIconKey } from "./language-icons.ts";
import { Marked } from "marked";
import { markedHighlight } from "marked-highlight";
import { closeHanging } from "$lib/shared/markdown/mend.ts";
import { isWebUrl } from "$lib/shared/markdown/file-links.ts";

const isMarkdownTag = (tag: string) => /^(?:markdown|md|mdx)$/i.test(tag.trim());

/** A fence that is still streaming shows as source; half-parsed markdown would reflow on every delta. */
let streamingNow = false;

const escape = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

const marked = new Marked(
	markedHighlight({
		emptyLangClass: "hljs",
		langPrefix: "hljs language-",
		highlight: (code, lang) => {
			// A markdown fence keeps its raw text, so the preview can be rendered from it.
			if (isMarkdownTag(lang)) return code;
			const hljs = highlighter();
			return hljs ? hljs.highlight(code, { language: hljs.getLanguage(lang) ? lang : "plaintext" }).value : escape(code);
		},
	}),
	{ gfm: true },
);

marked.use({
	renderer: {
		// A fenced block gets the desktop's header: the language with its icon, and a button that copies the code.
		// The page answers the button's clicks (see enhance-markdown), so this survives a re-render while streaming.
		code({ text, lang, escaped }) {
			const tag = (lang ?? "").match(/\S*/)?.[0] ?? "";
			const markdown = isMarkdownTag(tag);
			const plain = (escaped ? text : escape(text)).replace(/\n$/, "");
			const hljs = highlighter();
			const body = markdown && hljs ? hljs.highlight(text.replace(/\n$/, ""), { language: "markdown" }).value : plain;
			const icon = tag ? languageIconKey(tag) : undefined;
			const glyph = icon ? `<img class="code-lang-icon" src="${escape(fileIconUrl(icon, true))}" alt="" width="13" height="13">` : "";
			const copy = iconUrl("copy");
			const button = `<button type="button" class="code-copy" data-copy-code aria-label="Copy code" title="Copy code"><span class="ui-icon" style="--icon: url(&quot;${copy ? escape(copy) : ""}&quot;); --size: 11px"></span></button>`;
			const cls = tag ? `hljs language-${escape(tag)}` : "hljs";
			const source = `<pre><code class="${cls}">${body}\n</code></pre>`;
			const label = `<span class="code-lang">${glyph}${escape(tag.toLowerCase())}</span>`;
			if (!markdown || streamingNow) return `<div class="code-block"><div class="code-head">${label}${streamingNow ? "" : button}</div>${source}</div>`;
			// Settled markdown opens as a preview; the header button flips it to the source.
			const mode = `<button type="button" class="code-mode" data-code-mode title="Show source">Source</button>`;
			return `<div class="code-block" data-mode="preview"><div class="code-head">${label}${mode}${button}</div><div class="code-preview">${marked.parse(text, { async: false })}</div>${source}</div>`;
		},
		// A link to a web page opens in a new tab; anything else may be a file, which the page checks.
		link({ href, title, tokens }) {
			const text = this.parser.parseInline(tokens);
			const hint = title ? ` title="${escape(title)}"` : "";
			if (isWebUrl(href)) {
				return `<a href="${escape(href)}"${hint} target="_blank" rel="noopener noreferrer">${text}</a>`;
			}
			return `<a data-file-link="${escape(href)}"${hint}>${text}</a>`;
		},
		// An image that is not on the web lives on the server, so the page fetches it.
		image({ href, title, text }) {
			const hint = title ? ` title="${escape(title)}"` : "";
			if (/^(?:https?:|data:)/i.test(href)) return `<img src="${escape(href)}" alt="${escape(text)}"${hint} loading="lazy">`;
			return `<img data-local-image="${escape(href)}" alt="${escape(text)}"${hint}>`;
		},
	},
});

DOMPurify.addHook("afterSanitizeAttributes", (node) => {
	if (node.tagName === "A" && node.hasAttribute("target")) node.setAttribute("rel", "noopener noreferrer");
});

/** Safe HTML for markdown text. While it streams, a marker still open is closed for display. */
export function renderMarkdown(text: string, streaming = false): string {
	const source = streaming ? (closeHanging(text) ?? text) : text;
	streamingNow = streaming;
	return DOMPurify.sanitize(marked.parse(source, { async: false }), {
		ADD_ATTR: ["target", "data-file-link", "data-local-image", "data-copy-code", "data-code-mode", "data-mode"],
	});
}
