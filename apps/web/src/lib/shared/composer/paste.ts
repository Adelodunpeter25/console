import { utf8Length } from "../text.ts";

const MAX_LINES = 25;
const MAX_BYTES = 4 * 1024;

/** Whether a paste should become an uploaded file chip instead of filling the composer. */
export function isLargePaste(text: string): boolean {
	if (text.length > MAX_BYTES || utf8Length(text) > MAX_BYTES) return true;
	const breaks = text.split("\n").length - 1;
	return breaks + (text.endsWith("\n") ? 0 : 1) > MAX_LINES;
}
