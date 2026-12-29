import { create } from "@bufbuild/protobuf";
import type { AskQuestionRequest } from "$lib/gen/console/v1/event_pb";
import type {
	QueuedPrompt as WireQueued,
	SessionBootstrapResponse,
	SessionFileChange as WireChange,
	SessionHeader as WireHeader,
	SessionListItem as WireListItem,
	SessionMessagesPage,
} from "$lib/gen/console/v1/session_pb";
import { SessionHeaderSchema } from "$lib/gen/console/v1/session_pb";
import type { ChangeSummary } from "$lib/shared/change-summary.ts";
import { lines } from "$lib/shared/text.ts";
import {
	annotationFrom,
	type BrowserAnnotation,
	type ImageAttachment,
	resolveDisplay,
} from "./agent.ts";
import { type Turn, turnFrom } from "./chat.ts";
import { optionalNumber } from "./common.ts";
import { type Draft, draftFrom } from "./draft.ts";
import { type ThinkingLevel, thinkingLevelFrom } from "./model.ts";

/** One chat as the sidebar needs it. */
export type SessionListItem = {
	id: string;
	/** The first line of the stored title. */
	title: string;
	cwd: string;
	projectId?: string;
	createdAt: number;
	updatedAt: number;
	/** idle | working | done | needs_attention */
	status: string;
	rowStatus: string;
	readAction?: string;
	unread: boolean;
	titlePending: boolean;
	slug: string;
	provider: string;
	pinnedAt?: number;
	settledAt?: number;
	snoozedUntil?: number;
	deletedAt?: number;
	worktree?: { path: string; branch: string; repo: string };
	box?: { path: string; source: string; name: string };
	launchState?: string;
	launchKind?: string;
	launchError?: string;
};

export type SessionHeader = SessionListItem & {
	modelId: string;
	approvalMode: string;
	thinkingLevel?: ThinkingLevel;
	messageCount?: number;
};

export function sessionListItemFrom(item: WireListItem | WireHeader): SessionListItem {
	return {
		id: item.id,
		title: lines(item.title.trim())[0]?.trim() ?? "",
		cwd: item.cwd,
		projectId: item.projectId,
		createdAt: Number(item.createdAt),
		updatedAt: Number(item.updatedAt),
		status: item.status,
		rowStatus: item.rowStatus,
		readAction: item.readAction,
		unread: item.unread,
		titlePending: item.titlePending,
		slug: item.slug,
		provider: item.provider,
		pinnedAt: optionalNumber(item.pinnedAt),
		settledAt: optionalNumber(item.settledAt),
		snoozedUntil: optionalNumber(item.snoozedUntil),
		deletedAt: optionalNumber(item.deletedAt),
		worktree: item.worktree && {
			path: item.worktree.path,
			branch: item.worktree.branch,
			repo: item.worktree.repo,
		},
		box: item.box && { path: item.box.path, source: item.box.source, name: item.box.name },
		launchState: item.launchState,
		launchKind: item.launchKind,
		launchError: "launchError" in item ? item.launchError : undefined,
	};
}

export const sessionHeaderFrom = (header: WireHeader): SessionHeader => ({
	...sessionListItemFrom(header),
	modelId: header.modelId,
	approvalMode: header.approvalMode,
	thinkingLevel: thinkingLevelFrom(header.thinkingLevel),
	messageCount: header.messageCount,
});

export const sessionSortTime = (item: { createdAt: number; updatedAt: number }) =>
	Math.max(item.createdAt, item.updatedAt);

export const isSnoozed = (item: { snoozedUntil?: number }, now = Date.now()) =>
	item.snoozedUntil !== undefined && item.snoozedUntil > now;

/** Whether showing this chat should tell the server it was read. */
export const needsReadReport = (item: { unread: boolean; status: string }) =>
	item.unread || item.status === "needs_attention";

/** One file a turn changed. */
export type FileChange = {
	path: string;
	turnIndex: number;
	status: string;
	additions: number;
	deletions: number;
	reviewed: boolean;
	updatedAt: number;
	/** The prompt whose turn made the change. */
	userMessageId: string;
	toolCallId?: string;
	iconKey?: string;
};

export const fileChangeFrom = (change: WireChange): FileChange => ({
	path: change.path,
	turnIndex: change.turnIndex,
	status: change.status,
	additions: change.additions,
	deletions: change.deletions,
	reviewed: change.reviewed,
	updatedAt: Number(change.updatedAt),
	userMessageId: change.userMessageId,
	toolCallId: change.toolCallId,
	iconKey: change.iconKey,
});

/** A prompt waiting for the current run to finish. */
export type QueuedPrompt = {
	id: string;
	prompt: string;
	displayText: string;
	contextFiles: string[];
	attachments: ImageAttachment[];
	annotations: BrowserAnnotation[];
	modelId?: string;
	provider?: string;
	approvalMode?: string;
	createdAt?: number;
	sourceProvider?: string;
};

export const queuedPromptFrom = (queued: WireQueued): QueuedPrompt => ({
	id: queued.id,
	prompt: queued.prompt,
	displayText: resolveDisplay(queued.prompt, queued.contextFiles).displayText,
	contextFiles: queued.contextFiles,
	attachments: queued.attachments.map(({ data, mimeType }) => ({ data, mimeType })),
	annotations: queued.annotations.map(annotationFrom),
	modelId: queued.modelId,
	provider: queued.provider,
	approvalMode: queued.approvalMode,
	createdAt: Date.parse(queued.createdAt) || undefined,
	sourceProvider: queued.sourceProvider,
});

/** A question the agent asked; the run waits until it is answered. */
export type PendingQuestion = {
	requestId: string;
	question: string;
	options: string[];
	isMultiSelect: boolean;
	skippable: boolean;
	batchId?: string;
};

export const questionFrom = (request: AskQuestionRequest): PendingQuestion => ({
	requestId: request.requestId,
	question: request.question,
	options: request.options,
	isMultiSelect: request.isMultiSelect,
	skippable: request.skippable ?? false,
	batchId: request.batchId,
});

/** A detached shell or subagent that outlives the run that started it. */
export type BackgroundWork = {
	id: string;
	kind: string;
	status: string;
	createdAt: string;
	startedAt?: string;
	finishedAt?: string;
	summary?: string;
	error?: string;
	metadata: Record<string, string>;
};

export type TurnsPage = {
	header: SessionHeader;
	/** Oldest first. */
	turns: Turn[];
	hasMore: boolean;
	/** Pass as `before` to load the next older page. */
	nextCursor?: number;
};

const EMPTY_HEADER = create(SessionHeaderSchema);

export const turnsPageFrom = (
	page: Pick<SessionMessagesPage, "header" | "turns" | "hasMore" | "nextCursor">,
): TurnsPage => ({
	header: sessionHeaderFrom(page.header ?? EMPTY_HEADER),
	turns: page.turns.map(turnFrom),
	hasMore: page.hasMore,
	nextCursor: optionalNumber(page.nextCursor),
});

/** Everything needed to show a freshly opened chat. */
export type SessionBootstrap = TurnsPage & {
	changes: FileChange[];
	/** `changes` covers only the turns on this page. */
	changesPartial: boolean;
	changeSummary?: ChangeSummary;
	suggestions: string[];
	queue: QueuedPrompt[];
	backgroundWork: BackgroundWork[];
	draft?: Draft;
	questions: PendingQuestion[];
};

export function bootstrapFrom(response: SessionBootstrapResponse): SessionBootstrap {
	const summary = response.fileChangeSummary;
	return {
		...turnsPageFrom(response),
		changes: response.changes.map(fileChangeFrom),
		changesPartial: response.changesPartial,
		changeSummary: summary && {
			files: summary.files,
			additions: summary.additions,
			deletions: summary.deletions,
		},
		suggestions: response.suggestions,
		queue: response.queuedPrompts.map(queuedPromptFrom),
		backgroundWork: response.backgroundWork,
		draft: response.draft && draftFrom(response.draft),
		questions: response.pendingQuestions.map(questionFrom),
	};
}

/** One user prompt of a chat, including ones not loaded into the transcript. */
export type SessionPrompt = { id: string; createdAt: number; preview: string };

export type CreateSession = {
	cwd?: string;
	projectId?: string;
	modelId?: string;
	provider?: string;
	title?: string;
	approvalMode?: string;
	thinkingLevel?: ThinkingLevel;
};

export type UpdateSession = Omit<CreateSession, "projectId"> & {
	/** `null` means no project; leaving it out lets the server infer one from `cwd`. */
	projectId?: string | null;
	pinned?: boolean;
};
