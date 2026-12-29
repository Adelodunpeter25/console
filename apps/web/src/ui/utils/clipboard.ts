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

/** The words of a reply with the markdown marks left in, for Reply and Copy. */
export const quoted = (text: string) =>
	text
		.trim()
		.split("\n")
		.map((line) => `> ${line}`)
		.join("\n") + "\n\n";
