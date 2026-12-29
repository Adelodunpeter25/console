import { lines } from "./text.ts";

const PATH_KEYS = ["path", "filePath", "targetFile", "absolutePath"];

const isObject = (value: unknown): value is Record<string, unknown> =>
	typeof value === "object" && value !== null && !Array.isArray(value);

/** Scripts sometimes return JSON.stringify(text); decode one layer before showing it. */
function unwrapJsonString(text: string): string {
	try {
		const value: unknown = JSON.parse(text);
		return typeof value === "string" ? value : text;
	} catch {
		return text;
	}
}

/** Unwraps nested content envelopes and joins the text payloads. */
export function resultText(content: unknown): string {
	while (isObject(content) && "content" in content) content = content.content;
	if (typeof content === "string") return unwrapJsonString(content);
	if (isObject(content) && typeof content.text === "string") return unwrapJsonString(content.text);
	if (Array.isArray(content)) {
		return content
			.map((item) => (isObject(item) ? item.text : item))
			.filter((text) => typeof text === "string")
			.map(unwrapJsonString)
			.join("\n");
	}
	return JSON.stringify(content, null, 2) ?? "";
}

export function argumentPath(args: unknown): string | undefined {
	if (!isObject(args)) return undefined;
	return PATH_KEYS.map((key) => args[key]).find((value) => typeof value === "string");
}

/** Splits read-file output into its line numbers and its code. */
export function parseReadFileOutput(raw: string): { numbers: string; code: string } {
	const all = lines(raw);
	let from = 0;
	if (all[0]?.startsWith("File:")) {
		const blank = all.indexOf("", 1);
		if (blank > 1 && blank <= 7) from = blank;
	}
	const code = all.slice(from);
	const parsed = code.map((line) => /^\s*(\d+): ?(.*)$/su.exec(line));
	if (parsed.filter(Boolean).length * 2 > code.length) {
		return {
			numbers: parsed.map((match) => match?.[1] ?? "").join("\n"),
			code: parsed.map((match) => match?.[2] ?? "").join("\n"),
		};
	}
	return { numbers: code.map((_, index) => index + 1).join("\n"), code: code.join("\n") };
}
