import type { Theme, ThemedToken } from "@pierre/highlights/core";

type Highlight = (code: string, lang: string) => string | undefined;
export type Highlighter = { highlight: Highlight };

const keyword = { color: "#e2795b" };
const string = { color: "#9ad0a0" };
const attr = { color: "#e0b36a" };
const name = { color: "#8fb4e8" };

/** The app's code palette as a Zed-style theme. */
const theme: Theme = {
	name: "console-dark",
	appearance: "dark",
	style: {
		"editor.foreground": "#e2e2e2",
		syntax: {
			comment: { color: "#6f7680", font_style: "italic" },
			keyword: keyword,
			constant: attr,
			"constant.builtin": keyword,
			boolean: keyword,
			preproc: keyword,
			string: string,
			"string.regex": string,
			"string.escape": attr,
			"string.special": attr,
			number: attr,
			attribute: attr,
			property: attr,
			"property.json_key": attr,
			function: name,
			title: name,
			type: name,
			constructor: name,
			tag: keyword,
			selector: name,
			"diff.plus": string,
			"diff.minus": { color: "#e2726a" },
			"text.literal": string,
			link_uri: attr,
			link_text: name,
			"emphasis.strong": { font_weight: 700 },
			emphasis: { font_style: "italic" },
		},
	},
};

const escape = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

/** Escaped plain text, for before the highlighter has loaded or an unknown language. */
export const escapeCode = escape;

function span(token: ThemedToken, plain: string | undefined) {
	const text = escape(token.content);
	const flags = token.fontStyle ?? 0;
	const style = [
		token.color && token.color !== plain ? `color:${token.color}` : "",
		flags & 1 ? "font-style:italic" : "",
		flags & 2 ? "font-weight:700" : "",
		flags & 12 ? `text-decoration:${[flags & 4 ? "underline" : "", flags & 8 ? "line-through" : ""].join(" ").trim()}` : "",
	].filter(Boolean);
	return style.length ? `<span style="${style.join(";")}">${text}</span>` : text;
}

let api: Highlighter | undefined;
let loading: Promise<Highlighter> | undefined;

/** The highlighter once it has loaded; nothing before that, when code is shown plain. */
export const highlighter = () => api;

/** Fetches the highlighter the first time code is on screen, so a page without code never pays for it. */
export function loadHighlighter(): Promise<Highlighter> {
	loading ??= (async () => {
		const [core, response] = await Promise.all([
			import("@pierre/highlights/core"),
			fetch(new URL("@pierre/highlights/highlights.wasm", import.meta.url)),
		]);
		core.init(await WebAssembly.compile(await response.arrayBuffer()));
		api = {
			// HTML for the inside of a <code> element, or nothing when the language is not one the highlighter knows.
			highlight(code, lang) {
				if (!core.isSupportedLanguage(lang)) return undefined;
				const { tokens, fg } = core.codeToTokens(code, { lang, theme });
				return tokens.map((line) => line.map((token) => span(token, fg)).join("")).join("\n");
			},
		};
		return api;
	})();
	return loading;
}
