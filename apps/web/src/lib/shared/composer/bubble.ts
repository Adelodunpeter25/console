import { baseName } from "$lib/shared/path.ts";
import {
	type ComposerMention,
	chatChip,
	isWholeToken,
	mentionLabel,
	modelChip,
	parseChatRefs,
} from "./mentions.ts";

type Needle = { needle: string; path: string };

/**
 * Finds a message's attached paths in its visible text, for a message the
 * server has not resolved yet. Returns the text to show and chips over it.
 */
export function resolveBubble(
	content: string,
	contextFiles: readonly string[],
): { text: string; mentions: ComposerMention[] } {
	const pastes = contextFiles.filter(isPastePath);
	const needles: Needle[] = contextFiles
		.filter((path) => !isPastePath(path))
		.flatMap((path) => [
			{ needle: mentionLabel(path), path },
			{ needle: path, path },
			// Prompts sent from the phone keep `@path` in their text.
			{ needle: `@${path}`, path },
			{ needle: `@${mentionLabel(path)}`, path },
		]);
	for (const path of atMentionPaths(content)) {
		needles.push({ needle: path, path }, { needle: `@${path}`, path });
	}
	if (!needles.length && !pastes.length) return { text: content, mentions: [] };

	let text = "";
	const mentions: ComposerMention[] = [];
	let rest = content;
	let nextPaste = 0;

	const place = (path: string, label: string, end: number) => {
		mentions.push({ start: text.length, end: text.length + label.length, path, label });
		text += label;
		rest = rest.slice(end);
		if (rest.startsWith("  ")) {
			rest = rest.replace(/^ +/, "");
			if (rest) text += " ";
		}
	};

	while (rest) {
		const paste = nextPaste < pastes.length ? findPasteLabel(rest) : undefined;
		const found = findNeedle(rest, needles);
		if (paste && (!found || paste.start < found.start)) {
			text = withPrefix(text, rest.slice(0, paste.start));
			place(pastes[nextPaste], rest.slice(paste.start, paste.end), paste.end);
			nextPaste += 1;
		} else if (found) {
			text = withPrefix(text, rest.slice(0, found.start));
			const { needle, path } = found;
			place(
				path,
				needle.startsWith("@") ? mentionLabel(path) : needle,
				found.start + needle.length,
			);
		} else {
			text += rest;
			break;
		}
	}

	addRefs(
		mentions,
		parseChatRefs(text).map((ref) => ({ ...ref, ...chatChip(ref.slug) })),
	);
	addRefs(mentions, modelRefs(text));
	return { text, mentions };
}

function findNeedle(rest: string, needles: Needle[]) {
	for (const { needle, path } of needles) {
		const start = needle ? rest.indexOf(needle) : -1;
		if (start >= 0 && isWholeToken(rest, start, start + needle.length)) {
			return { start, needle, path };
		}
	}
	return undefined;
}

function withPrefix(text: string, prefix: string): string {
	// A mention at the start of the message drops leading whitespace.
	if (!prefix || (!text && !prefix.trim())) return text;
	if (!/\s$/u.test(prefix)) return text + prefix;
	const joined = text + prefix.replace(/ +$/, "");
	return joined && !joined.endsWith("\n") ? `${joined} ` : joined;
}

/** The next `pasted 5,000 lines` label standing on its own. */
function findPasteLabel(rest: string) {
	for (const match of rest.matchAll(/pasted [\d,]+ lines/g)) {
		const end = match.index + match[0].length;
		if (isWholeToken(rest, match.index, end)) return { start: match.index, end };
	}
	return undefined;
}

const isPastePath = (path: string) =>
	path.includes("/pastes/") || baseName(path).startsWith("pasted-");

const atMentionPaths = (content: string) =>
	[...content.matchAll(/(?<!\S)@([A-Za-z0-9_./-]+)/gu)].map((match) => match[1]);

function modelRefs(text: string): ComposerMention[] {
	// Catalog ids always hold a letter; `#123` is usually a number from tool output.
	return [...text.matchAll(/(?<!\S)#([A-Za-z0-9_.-]*[A-Za-z][A-Za-z0-9_.-]*)(?!\S)/gu)].map(
		(match) => ({ start: match.index, end: match.index + match[0].length, ...modelChip(match[1]) }),
	);
}

function addRefs(mentions: ComposerMention[], refs: ComposerMention[]) {
	for (const { start, end, path, label } of refs) {
		if (mentions.every((m) => m.end <= start || m.start >= end)) {
			mentions.push({ start, end, path, label });
		}
	}
}
