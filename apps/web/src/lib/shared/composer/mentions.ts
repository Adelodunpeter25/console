import { baseName } from "$lib/shared/path.ts";
import { charAt, charBefore, isSpace } from "$lib/shared/text.ts";

/** A chip over `text.slice(start, end)`, which always equals `label`. */
export type ComposerMention = {
	start: number;
	end: number;
	/** What the prompt sends: a full path, or a prefixed skill, chat, image or model reference. */
	path: string;
	label: string;
};

/** A chip whose upload has not landed. Its placeholder path must stay out of the prompt. */
export type MentionStatus = "uploading" | "failed";

const SKILL_PREFIX = "skill:";
const CHAT_PREFIX = "chat:";
/** The number is the 1-based position of the matching attachment. */
const IMAGE_PREFIX = "image:";
const MODEL_PREFIX = "model:";

export type Chip = Pick<ComposerMention, "path" | "label">;

const chip = (path: string): Chip => ({ path, label: mentionLabel(path) });

export const fileChip = (path: string) => chip(path);
export const skillChip = (name: string) => chip(SKILL_PREFIX + name);
export const chatChip = (slug: string) => chip(CHAT_PREFIX + slug);
export const imageChip = (number: number) => chip(IMAGE_PREFIX + number);
export const modelChip = (modelId: string, provider?: string) =>
	chip(MODEL_PREFIX + (provider === undefined ? modelId : `${provider}:${modelId}`));

/** The 1-based attachment number, when this is an image chip. */
export function imageNumber(mention: Chip): number | undefined {
	const match = /^image:(\d+)$/.exec(mention.path);
	return match ? Number(match[1]) : undefined;
}

/** What a chip stands for, so a client can pick its icon. */
export function mentionKind(path: string): "skill" | "chat" | "image" | "model" | "file" {
	if (path.startsWith(SKILL_PREFIX)) return "skill";
	if (path.startsWith(CHAT_PREFIX)) return "chat";
	if (path.startsWith(IMAGE_PREFIX)) return "image";
	return path.startsWith(MODEL_PREFIX) ? "model" : "file";
}

/** The text a mention path shows as a chip. */
export function mentionLabel(path: string): string {
	switch (mentionKind(path)) {
		case "skill":
			return `/${path.slice(SKILL_PREFIX.length)}`;
		case "chat":
			return `$${path.slice(CHAT_PREFIX.length)}`;
		case "image":
			return `[Image ${path.slice(IMAGE_PREFIX.length)}]`;
		case "model": {
			const model = path.slice(MODEL_PREFIX.length);
			return `#${model.slice(model.indexOf(":") + 1)}`;
		}
		case "file": {
			const clean = path.replace(/[/\\]+$/, "");
			return baseName(clean) || clean;
		}
	}
}

/** Paths of the file mentions only; every other chip is text the agent reads. */
export const contextFilePaths = (mentions: readonly ComposerMention[]) =>
	mentions.filter((m) => mentionKind(m.path) === "file").map((m) => m.path);

export type ChatRef = { start: number; end: number; slug: string };

/**
 * Finds `$ref` tokens the way the server does (shared cases live in
 * `proto/testdata/session/chat_refs.json`). A digit-led token only counts when
 * it looks like an id, so prices stay plain text.
 */
export function parseChatRefs(text: string): ChatRef[] {
	const refs: ChatRef[] = [];
	// Single spaces between words belong to the ref, for multi-word titles.
	const token = /[A-Za-z0-9_-]*(?: [A-Za-z0-9_-]+)*/y;
	for (let at = text.indexOf("$"); at >= 0; at = text.indexOf("$", at + 1)) {
		const before = charBefore(text, at);
		if (before && !isSpace(before) && !"([{\"'<".includes(before)) continue;
		token.lastIndex = at + 1;
		const raw = token.exec(text)?.[0] ?? "";
		const slug = raw.replace(/^[-_ ]+|[-_ ]+$/g, "");
		const looksLikeId = slug.includes("-") && slug.length >= 8;
		if (!slug || (/^\d/.test(slug) && !looksLikeId)) continue;
		refs.push({ start: at, end: at + 1 + raw.length, slug });
	}
	return refs;
}

/** Moves mentions along with an edit and drops the ones it touched. */
export function adjustMentions(
	mentions: readonly ComposerMention[],
	edit: { start: number; end: number },
	insertedLength: number,
): ComposerMention[] {
	const delta = insertedLength - (edit.end - edit.start);
	return mentions.flatMap((mention) => {
		if (edit.end <= mention.start) {
			return [{ ...mention, start: mention.start + delta, end: mention.end + delta }];
		}
		return edit.start >= mention.end ? [mention] : [];
	});
}

/** Drops mentions whose text no longer matches, then sorts and dedupes the rest. */
export function reconcileMentions(
	mentions: readonly ComposerMention[],
	text: string,
): ComposerMention[] {
	return mentions
		.filter((m) => m.start < m.end && text.slice(m.start, m.end) === m.label)
		.sort((a, b) => a.start - b.start)
		.filter((m, i, all) => i === 0 || all[i - 1].start !== m.start || all[i - 1].end !== m.end);
}

/** Whether `start..end` stands alone: at an edge of the text or between whitespace. */
export function isWholeToken(text: string, start: number, end: number) {
	const before = charBefore(text, start);
	const after = charAt(text, end);
	return (!before || isSpace(before)) && (!after || isSpace(after));
}

/**
 * Finds each path's chip text in `text`, for a recalled or queued prompt where
 * the paths are known but their positions are not.
 */
export function mentionsFromContextFiles(
	text: string,
	contextFiles: readonly string[],
): ComposerMention[] {
	const mentions: ComposerMention[] = [];
	let from = 0;
	for (const path of contextFiles) {
		const label = mentionLabel(path);
		const start = text.indexOf(label, from);
		if (start < 0) continue;
		const end = start + label.length;
		if (!isWholeToken(text, start, end)) continue;
		mentions.push({ start, end, path, label });
		from = end;
	}
	return mentions;
}
