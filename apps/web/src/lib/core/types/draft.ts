import { create } from "@bufbuild/protobuf";
import { type ChatDraft as WireDraft, ChatDraftSchema } from "../../gen/console/v1/draft_pb";
import type { ComposerMention } from "../../shared/composer/mentions.ts";
import { byteToIndex, indexToByte } from "../../shared/text.ts";

export type DraftComment = {
	id: string;
	path: string;
	startLine: number;
	endLine: number;
	text: string;
	/** The commented lines as they were. */
	snippet: string;
};

export type Draft = {
	text: string;
	mentions: ComposerMention[];
	comments: DraftComment[];
	/** When a person last edited it; the newest draft wins on every device. */
	updatedAt: number;
};

export function draftFrom(draft: WireDraft): Draft {
	const { text } = draft;
	return {
		text,
		mentions: draft.mentions.map(({ start, end, path, label }) => ({
			start: byteToIndex(text, start),
			end: byteToIndex(text, end),
			path,
			label,
		})),
		comments: draft.comments.map(({ $typeName: _name, $unknown: _unknown, ...comment }) => comment),
		updatedAt: Number(draft.updatedAt),
	};
}

export const draftToWire = (sessionId: string, draft: Draft): WireDraft =>
	create(ChatDraftSchema, {
		sessionId,
		text: draft.text,
		mentions: draft.mentions.map(({ start, end, path, label }) => ({
			start: indexToByte(draft.text, start),
			end: indexToByte(draft.text, end),
			path,
			label,
		})),
		comments: draft.comments,
		updatedAt: BigInt(draft.updatedAt),
	});
