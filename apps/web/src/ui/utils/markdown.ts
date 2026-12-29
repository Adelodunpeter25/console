import DOMPurify from "dompurify";
import hljs from "highlight.js/lib/common";
import { Marked } from "marked";
import { markedHighlight } from "marked-highlight";
import { closeHanging } from "$lib/shared/markdown/mend.ts";

const marked = new Marked(
	markedHighlight({
		emptyLangClass: "hljs",
		langPrefix: "hljs language-",
		highlight: (code, lang) =>
			hljs.highlight(code, { language: hljs.getLanguage(lang) ? lang : "plaintext" }).value,
	}),
	{ gfm: true },
);

marked.use({
	renderer: {
		link({ href, title, tokens }) {
			const text = this.parser.parseInline(tokens);
			const hint = title ? ` title="${title}"` : "";
			return `<a href="${href}"${hint} target="_blank" rel="noopener noreferrer">${text}</a>`;
		},
	},
});

DOMPurify.addHook("afterSanitizeAttributes", (node) => {
	if (node.tagName === "A") node.setAttribute("rel", "noopener noreferrer");
});

/** Safe HTML for markdown text. While it streams, a marker still open is closed for display. */
export function renderMarkdown(text: string, streaming = false): string {
	const source = streaming ? (closeHanging(text) ?? text) : text;
	return DOMPurify.sanitize(marked.parse(source, { async: false }), { ADD_ATTR: ["target"] });
}
