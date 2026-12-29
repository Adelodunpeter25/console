import { create } from "@bufbuild/protobuf";
import { type ChatDraft as WireDraft, ChatDraftSchema } from "$lib/gen/console/v1/draft_pb";
import type { ComposerMention } from "$lib/shared/composer/mentions.ts";
import { byteToIndex, indexToByte } from "$lib/shared/text.ts";

export type DraftComment = {
	id: string;
	path: string;
	startLine: number;
	endLine: number;
	text: string;
	/** The commented lines as they were. */
	snippet: string;
};

/** What the new-chat card had picked when it was left. */
export type FloatingChoices = {
	projectId: string;
	branchMode: "project" | "new_worktree" | "from_branch";
	branchName: string;
	worktreeBase: string;
	provider: string;
	modelId: string;
	thinkingLevel: string;
	approvalMode: string;
	serverId: string;
	box: boolean;
};

export type Draft = {
	text: string;
	mentions: ComposerMention[];
	comments: DraftComment[];
	/** When a person last edited it; the newest draft wins on every device. */
	updatedAt: number;
	floating?: FloatingChoices;
};

const BRANCH_MODES = ["project", "new_worktree", "from_branch"] as const;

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
		floating: draft.floating && {
			projectId: draft.floating.projectId,
			branchMode: BRANCH_MODES.find((mode) => mode === draft.floating?.branchMode) ?? "project",
			branchName: draft.floating.branchName,
			worktreeBase: draft.floating.worktreeBase,
			provider: draft.floating.provider,
			modelId: draft.floating.modelId,
			thinkingLevel: draft.floating.thinkingLevel,
			approvalMode: draft.floating.approvalMode,
			serverId: draft.floating.serverId,
			box: draft.floating.box,
		},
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
		floating: draft.floating,
	});
