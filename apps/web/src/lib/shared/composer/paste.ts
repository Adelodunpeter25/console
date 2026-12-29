import { utf8Length } from "$lib/shared/text.ts";

const MAX_LINES = 25;
const MAX_BYTES = 4 * 1024;

/** Lines in a paste; a final line break does not start one more. */
export const pasteLines = (text: string) => text.split("\n").length - (text.endsWith("\n") ? 1 : 0);

/** Whether a paste should become an uploaded file chip instead of filling the composer. */
export const isLargePaste = (text: string) =>
	text.length > MAX_BYTES || utf8Length(text) > MAX_BYTES || pasteLines(text) > MAX_LINES;
