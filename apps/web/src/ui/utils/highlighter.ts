import type { HLJSApi } from "highlight.js";

let api: HLJSApi | undefined;
let loading: Promise<HLJSApi> | undefined;

/** The highlighter once it has loaded; nothing before that, when code is shown plain. */
export const highlighter = () => api;

/** Fetches the highlighter the first time code is on screen, so a page without code never pays for it. */
export function loadHighlighter(): Promise<HLJSApi> {
	loading ??= import("highlight.js/lib/common").then((module) => (api = module.default));
	return loading;
}
