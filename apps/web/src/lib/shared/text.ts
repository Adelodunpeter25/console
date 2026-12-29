const encoder = new TextEncoder();
const WHITE_SPACE = /^\p{White_Space}$/u;

export const isSpace = (char: string) => WHITE_SPACE.test(char);

export const utf8Length = (text: string) => encoder.encode(text).length;

/** Lines without their endings; a trailing newline closes the last line instead of opening one. */
export function lines(text: string): string[] {
	if (!text) return [];
	const parts = text.split("\n");
	if (parts.at(-1) === "") parts.pop();
	return parts.map((line) => (line.endsWith("\r") ? line.slice(0, -1) : line));
}

/** The character that ends at `index`, whole even outside the BMP. */
export function charBefore(text: string, index: number): string {
	const low = text.charCodeAt(index - 1);
	const pair = index > 1 && low >= 0xdc00 && low <= 0xdfff;
	return text.slice(pair ? index - 2 : Math.max(index - 1, 0), index);
}

/** The character that starts at `index`, whole even outside the BMP. */
export function charAt(text: string, index: number): string {
	const point = text.codePointAt(index);
	return point === undefined ? "" : String.fromCodePoint(point);
}

/** The server counts ranges in UTF-8 bytes; JavaScript strings count UTF-16 units. */
export function byteToIndex(text: string, bytes: number): number {
	let seen = 0;
	let index = 0;
	while (index < text.length && seen < bytes) {
		const char = charAt(text, index);
		seen += utf8Length(char);
		index += char.length;
	}
	return index;
}

export const indexToByte = (text: string, index: number) => utf8Length(text.slice(0, index));
