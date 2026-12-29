/** Copies text; false when the browser refuses, as it does outside a secure page. */
export async function copyText(text: string): Promise<boolean> {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		const area = Object.assign(document.createElement("textarea"), { value: text });
		area.style.position = "fixed";
		area.style.opacity = "0";
		document.body.append(area);
		area.select();
		const done = document.execCommand("copy");
		area.remove();
		return done;
	}
}

/**
 * A selection as a quote for the composer: each non-empty line gets `> `, and a blank
 * line follows for the reply. Blank lines inside stay unquoted. Nothing for blank text.
 */
export function citeQuote(selected: string): string | undefined {
	const trimmed = selected.trim();
	if (!trimmed) return undefined;
	const lines = trimmed.split(/\r?\n/).map((line) => (line.trim() ? `> ${line.trimEnd()}\n` : "\n"));
	return `${lines.join("")}\n`;
}
