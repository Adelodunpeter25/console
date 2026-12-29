import { charBefore, isSpace } from "$lib/shared/text.ts";

export type TriggerKind = "slash" | "file" | "chat" | "model";

export type ComposerTrigger = {
	kind: TriggerKind;
	/** Index of the `/`, `$`, `#` or `@`. */
	start: number;
	/** Text after the trigger character. */
	query: string;
};

/**
 * Finds the trigger right before `cursor`. Each needs a boundary before it, so
 * prose and URLs do not open the suggestion popup.
 */
export function detectTrigger(text: string, cursor: number): ComposerTrigger | undefined {
	const before = text.slice(0, cursor);
	const startsWord = (index: number) => index === 0 || isSpace(charBefore(before, index));

	let slash = before.lastIndexOf("/");
	while (slash > 0 && !startsWord(slash)) slash = before.lastIndexOf("/", slash - 1);
	if (slash >= 0) {
		const query = before.slice(slash + 1);
		if (/^[A-Za-z0-9_:-]*$/.test(query)) return { kind: "slash", start: slash, query };
	}

	const dollar = before.lastIndexOf("$");
	if (dollar >= 0) {
		const query = before.slice(dollar + 1);
		const boundary = startsWord(dollar) || "([{<\"'".includes(charBefore(before, dollar));
		if (
			boundary &&
			/^[A-Za-z0-9_ -]*$/.test(query) &&
			// A trailing space ends the ref, so a picked `$slug ` does not reopen the popup.
			!query.endsWith(" ") &&
			!/^\d+$/.test(query.trim())
		) {
			return { kind: "chat", start: dollar, query };
		}
	}

	const hash = before.lastIndexOf("#");
	if (hash >= 0 && startsWord(hash)) {
		const query = before.slice(hash + 1);
		if (/^[A-Za-z0-9_.-]*$/.test(query)) return { kind: "model", start: hash, query };
	}

	const at = before.lastIndexOf("@");
	if (at >= 0 && startsWord(at)) {
		const query = before.slice(at + 1);
		if (/^[A-Za-z0-9_./-]*$/.test(query)) return { kind: "file", start: at, query };
	}
	return undefined;
}

/** The server's chat-title slug: lowercase, with every other run collapsed to one `-`. */
export const slugifyTitle = (title: string) =>
	title
		.toLowerCase()
		.replace(/[^\p{Alphabetic}\p{N}]+/gu, "-")
		.replace(/^-|-$/g, "");
