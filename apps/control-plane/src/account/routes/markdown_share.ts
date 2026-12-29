import { marked } from "marked";

/** Wraps shared markdown in a self-contained rendered page. The snapshot
 * stays markdown on disk; rendering happens at serve time, so existing
 * shares start rendering without re-sharing. */
export function markdownSharePage(title: string, markdown: string): string {
	const body = marked.parse(markdown, { async: false }) as string;
	return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(title)}</title>
<style>
:root { color-scheme: light dark; }
body {
	max-width: 46rem; margin: 0 auto; padding: 3rem 1.25rem 6rem;
	font: 16px/1.65 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
	color: #1f2328; background: #fff;
}
h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 1.6em 0 0.6em; }
h1, h2 { padding-bottom: 0.3em; border-bottom: 1px solid #d1d9e0; }
p, ul, ol, blockquote, table, pre { margin: 0 0 1em; }
a { color: #0969da; }
code { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.9em;
	background: #f0f2f5; padding: 0.15em 0.4em; border-radius: 6px; }
pre { background: #f0f2f5; padding: 1em; border-radius: 8px; overflow-x: auto; }
pre code { background: none; padding: 0; }
blockquote { border-left: 3px solid #d1d9e0; padding-left: 1em; color: #59636e; }
table { border-collapse: collapse; }
th, td { border: 1px solid #d1d9e0; padding: 0.4em 0.8em; }
img { max-width: 100%; }
hr { border: none; border-top: 1px solid #d1d9e0; }
@media (prefers-color-scheme: dark) {
	body { color: #e6edf3; background: #0d1117; }
	h1, h2 { border-color: #30363d; }
	a { color: #4493f8; }
	code, pre { background: #1b2129; }
	blockquote { border-color: #30363d; color: #9198a1; }
	th, td { border-color: #30363d; }
	hr { border-color: #30363d; }
}
</style>
</head>
<body>
${body}
</body>
</html>
`;
}

function escapeHtml(s: string): string {
	return s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
}
