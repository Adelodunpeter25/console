import { isSpace, lines } from "$lib/shared/text.ts";

/**
 * Closes hanging inline markers in a streaming markdown tail, so `**bold` does
 * not show as literal text and then reflow when its closer arrives. The scan is
 * deliberately approximate: the next append repairs any misjudgement. Apply it
 * to displayed text only, never to stored text.
 */

/** Destination of a link whose URL is still streaming; it must not be clickable. */
export const PENDING_LINK_URL = "console:pending-link";

const ZERO_WIDTH_SPACE = "\u200b";

type OpenDelimiter = {
	marker: string;
	/** Closers still owed; a short closer (`**a*`) reduces it. */
	owed: number;
	/** Position just past the opening run. */
	openedAt: number;
};

/** The mended text, or `undefined` when nothing hangs. */
export function closeHanging(text: string): string | undefined {
	const chars = Array.from(text);
	let delimiters: OpenDelimiter[] = [];
	const brackets: number[] = [];
	let code: { run: number; contentAt: number } | undefined;
	let lastContent = -1;
	/** Position of the `]` whose `](…` URL runs off the end. */
	let pendingUrl = -1;

	const runLength = (start: number) => {
		let end = start;
		while (chars[end] === chars[start] && end < chars.length) end += 1;
		return end - start;
	};

	const scanDelimiter = (marker: string, run: number, index: number) => {
		const runEnd = index + run - 1;
		// A lone `~` is literal: strikethrough needs `~~`.
		if (marker === "~" && run < 2) {
			lastContent = runEnd;
			return;
		}
		const before = chars[index - 1];
		const after = chars[index + run];
		const open = delimiters.findLastIndex((d) => d.marker === marker);
		if (before && !isSpace(before) && open >= 0 && lastContent >= delimiters[open].openedAt) {
			const { owed } = delimiters[open];
			if (run >= owed) {
				delimiters.length = open;
			} else {
				delimiters[open].owed = owed - run;
				delimiters.length = open + 1;
			}
			lastContent = runEnd;
			return;
		}
		const intraword = marker === "_" && before && /[\p{Alphabetic}\p{N}]/u.test(before);
		if (!intraword && after && !isSpace(after)) {
			delimiters.push({ marker, owed: run, openedAt: index + run });
		} else {
			lastContent = runEnd;
		}
	};

	let index = 0;
	while (index < chars.length) {
		const char = chars[index];
		if (!code && char === "\\") {
			if (index + 1 < chars.length) lastContent = index + 1;
			index += 2;
		} else if (char === "`") {
			const run = runLength(index);
			if (!code) {
				code = { run, contentAt: index + run };
			} else {
				if (run === code.run) code = undefined;
				lastContent = index + run - 1;
			}
			index += run;
		} else if (code) {
			lastContent = index;
			index += 1;
		} else if (char === "*" || char === "_" || char === "~") {
			const run = runLength(index);
			scanDelimiter(char, run, index);
			index += run;
		} else if (char === "[") {
			brackets.push(index);
			index += 1;
		} else if (char === "]") {
			const open = brackets.pop();
			if (open !== undefined) {
				// Emphasis opened inside a completed `[…]` and never closed there stays literal.
				delimiters = delimiters.filter((d) => d.openedAt < open);
				if (chars[index + 1] === "(") {
					const close = urlEnd(chars, index + 2);
					if (close < 0) {
						pendingUrl = index;
						break;
					}
					lastContent = close;
					index = close + 1;
					continue;
				}
			}
			lastContent = index;
			index += 1;
		} else {
			if (!isSpace(char)) lastContent = index;
			index += 1;
		}
	}

	const slice = (from: number, to?: number) => chars.slice(from, to).join("");
	const closersBefore = (limit: number) =>
		delimiters
			// An opener with nothing after it stays literal instead of becoming an empty bold.
			.filter((d) => d.openedAt < limit && lastContent >= d.openedAt)
			.reverse()
			.map((d) => d.marker.repeat(d.owed))
			.join("");
	// Closers sit right after the last content: one preceded by whitespace would open a new run.
	const contentEnd = lastContent < 0 ? chars.length : lastContent + 1;

	if (pendingUrl >= 0) {
		const cut = Math.min(contentEnd, pendingUrl);
		return `${slice(0, cut)}${closersBefore(pendingUrl)}${slice(cut, pendingUrl)}](${PENDING_LINK_URL})`;
	}

	let closers = code && lastContent >= code.contentAt ? "`".repeat(code.run) : "";
	closers += closersBefore(chars.length);
	const bracket = brackets.at(-1);
	if (bracket !== undefined && lastContent > bracket) closers += `](${PENDING_LINK_URL})`;

	const guard = needsSetextGuard(text);
	if (!closers && !guard) return undefined;
	return slice(0, contentEnd) + closers + slice(contentEnd) + (guard ? ZERO_WIDTH_SPACE : "");
}

/** Position of the `)` that balances a link's URL, or -1 while it is still streaming. */
function urlEnd(chars: string[], from: number): number {
	let depth = 0;
	for (let i = from; i < chars.length; i += 1) {
		if (chars[i] === "(") depth += 1;
		else if (chars[i] === ")") {
			if (depth === 0) return i;
			depth -= 1;
		}
	}
	return -1;
}

/** A last line of only `-` or `=` under text flashes that text as a heading for one chunk. */
function needsSetextGuard(text: string): boolean {
	if (text.endsWith("\n")) return false;
	const [previous, last] = lines(text).slice(-2);
	if (last === undefined || !/^(?:-+|=+)$/.test(last.trimEnd())) return false;
	return !!previous.trim() && !/^[-=#>`]/.test(previous.trim());
}
