import type { MessageMention } from "$lib/index.ts";

export type Segment =
	| { type: "text"; text: string }
	| { type: "chip"; label: string; kind?: string; path: string; index: number };

/** A message's display text cut into plain text and the chips that sit inside it. */
export function splitMentions(text: string, mentions: readonly MessageMention[]): Segment[] {
	const inline = mentions
		.filter(({ start, end }) => end > start && end <= text.length)
		.toSorted((a, b) => a.start - b.start);
	const segments: Segment[] = [];
	let at = 0;
	for (const [index, mention] of inline.entries()) {
		if (mention.start < at) continue;
		if (mention.start > at) segments.push({ type: "text", text: text.slice(at, mention.start) });
		segments.push({
			type: "chip",
			label: mention.label || text.slice(mention.start, mention.end),
			kind: mention.kind,
			path: mention.path,
			index,
		});
		at = mention.end;
	}
	if (at < text.length) segments.push({ type: "text", text: text.slice(at) });
	return segments;
}
