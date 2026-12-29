import DOMPurify from "dompurify";
import { highlighter } from "./highlighter.ts";
import { Marked } from "marked";
import { markedHighlight } from "marked-highlight";
import { closeHanging } from "$lib/shared/markdown/mend.ts";
import { isWebUrl } from "$lib/shared/markdown/file-links.ts";

const escape = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

const marked = new Marked(
	markedHighlight({
		emptyLangClass: "hljs",
		langPrefix: "hljs language-",
		highlight: (code, lang) => {
			const hljs = highlighter();
			return hljs ? hljs.highlight(code, { language: hljs.getLanguage(lang) ? lang : "plaintext" }).value : escape(code);
		},
	}),
	{ gfm: true },
);

marked.use({
	renderer: {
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
	return DOMPurify.sanitize(marked.parse(source, { async: false }), {
		ADD_ATTR: ["target", "data-file-link", "data-local-image"],
	});
}
