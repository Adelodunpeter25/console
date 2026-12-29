import { resolveBubble } from "../../shared/composer/bubble.ts";
import { splitFileComments } from "../../shared/composer/file-comments.ts";
import { byteToIndex } from "../../shared/text.ts";
import { toMillis } from "../../shared/time.ts";
import type {
	BrowserAnnotation as WireAnnotation,
	AgentAssistantMessage as WireAssistant,
	AssistantContentPart as WirePart,
	ToolCall as WireToolCall,
	ToolResult as WireToolResult,
	AgentUserMessage as WireUser,
} from "../../gen/console/v1/message_pb";
import { jsonBytes } from "./common.ts";

/** Bits of `kindFlags`, matching the server's tool classification. */
export const TOOL_KIND = { edit: 1, write: 2, read: 4, fileTarget: 8, subagent: 16 } as const;

export type ToolCall = {
	id: string;
	name: string;
	/** What the row shows: the server's label, or the raw name in old sessions. */
	label: string;
	arguments: unknown;
	kindFlags: number;
	icon?: string;
	summary?: string;
	/** Message to load the arguments from, when a page left them out. */
	argumentsMessageId?: string;
};

export type ToolResult = {
	toolCallId: string;
	toolName?: string;
	content: unknown;
	isError: boolean;
	visual?: { version: number; spec: unknown };
	html?: { path: string; title: string; height: number; snapshot?: Uint8Array };
	mcpApp?: {
		serverId: string;
		tool: string;
		resourceUri: string;
		toolInput: unknown;
		toolResult: unknown;
	};
	/** Tool calls a code script made, in start order. */
	calls: { tool: string; summary: string; isError: boolean }[];
	/** Size of a body the server left out or shortened; 0 when `content` is whole. */
	omittedSize: number;
	/** Message to load the whole body from. */
	resultMessageId?: string;
};

export type ImageAttachment = {
	/** Base64, or a `ref:` the server serves through the images route. */
	data: string;
	mimeType: string;
	/** Server path once uploaded; a request then carries only the path. */
	path?: string;
};

export type BrowserAnnotation = Omit<WireAnnotation, "$typeName" | "$unknown" | "dimensions"> & {
	dimensions?: { x: number; y: number; width: number; height: number };
};

/** A chip over `displayText`, or a file comment with an empty range. */
export type MessageMention = {
	start: number;
	end: number;
	path: string;
	label: string;
	kind?: string;
	lines?: string;
	comment?: string;
};

export type UserMessage = {
	/** Absent until the server has stored the message. */
	id?: string;
	content: string;
	/** `content` without its file-comment blocks. */
	displayText: string;
	mentions: MessageMention[];
	contextFiles: string[];
	attachments: ImageAttachment[];
	annotations: BrowserAnnotation[];
	createdAt?: number;
	/** Absent for messages stored before the server recorded it. */
	approvalMode?: string;
	/** Who sent it, when that was not a person in this chat. */
	source?: string;
	sourceProvider?: string;
};

export type AssistantPart =
	| { type: "text"; text: string }
	| { type: "thinking"; text: string }
	| { type: "toolCall"; call: ToolCall }
	| { type: "image"; data: string; mimeType: string };

export type AssistantMessage = {
	id?: string;
	parts: AssistantPart[];
	stopReason?: string;
	createdAt?: number;
	tokPerSec?: number;
};

export function toolCallFrom(call: WireToolCall): ToolCall {
	return {
		id: call.id,
		name: call.name,
		label: call.label ?? call.name,
		arguments: jsonBytes(call.arguments),
		kindFlags: call.kindFlags ?? 0,
		icon: call.icon,
		summary: call.summary,
	};
}

export function toolResultFrom(result: WireToolResult): ToolResult {
	const { visual, html, mcpApp } = result;
	const spec = visual ? jsonBytes(visual.spec) : null;
	return {
		toolCallId: result.toolCallId,
		toolName: result.toolName,
		content: jsonBytes(result.content),
		isError: result.isError ?? false,
		visual: visual && spec !== null ? { version: visual.version, spec } : undefined,
		html: html?.path
			? {
					path: html.path,
					title: html.title,
					height: html.height,
					snapshot: html.snapshot?.length ? html.snapshot : undefined,
				}
			: undefined,
		mcpApp:
			mcpApp?.serverId && mcpApp.resourceUri
				? {
						serverId: mcpApp.serverId,
						tool: mcpApp.toolName,
						resourceUri: mcpApp.resourceUri,
						toolInput: jsonBytes(mcpApp.toolInput),
						toolResult: jsonBytes(mcpApp.toolResult),
					}
				: undefined,
		calls: result.calls.map(({ tool, summary, isError }) => ({ tool, summary, isError })),
		omittedSize: 0,
	};
}

/** Display text and chips for a message the server has not resolved yet. */
export function resolveDisplay(content: string, contextFiles: readonly string[]) {
	const { text: own, comments } = splitFileComments(content);
	const { text, mentions } = resolveBubble(own, contextFiles);
	const chips: MessageMention[] = comments.map(({ path, lines, text: comment }) => ({
		start: 0,
		end: 0,
		path,
		label: "",
		kind: "file_comment",
		lines,
		comment,
	}));
	return { displayText: text, mentions: [...mentions, ...chips] };
}

export function userMessageFrom(
	user: WireUser,
	stamp: { id?: string; createdAt?: number } = {},
): UserMessage {
	const text = user.displayText;
	const display =
		text === undefined
			? resolveDisplay(user.content, user.contextFiles)
			: {
					displayText: text,
					mentions: user.mentions.map(({ start, end, path, label, kind, lines, comment }) => ({
						start: byteToIndex(text, start),
						end: byteToIndex(text, end),
						path,
						label,
						kind,
						lines,
						comment,
					})),
				};
	return {
		...stamp,
		...display,
		content: user.content,
		contextFiles: user.contextFiles,
		attachments: user.attachments.map(({ data, mimeType }) => ({ data, mimeType })),
		annotations: user.annotations.map(annotationFrom),
		approvalMode: user.approvalMode,
		source: user.source,
		sourceProvider: user.sourceProvider,
	};
}

export function annotationFrom(annotation: WireAnnotation): BrowserAnnotation {
	const { $typeName: _name, $unknown: _unknown, dimensions, ...rest } = annotation;
	if (!dimensions) return rest;
	const { x, y, width, height } = dimensions;
	return { ...rest, dimensions: { x, y, width, height } };
}

export function assistantMessageFrom(
	message: WireAssistant,
	createdAt?: bigint,
): AssistantMessage {
	return {
		id: message.id || undefined,
		parts: message.content.flatMap(assistantPartFrom),
		stopReason: message.stopReason || undefined,
		createdAt: createdAt === undefined ? undefined : toMillis(Number(createdAt)),
		tokPerSec: message.tokPerSec,
	};
}

function assistantPartFrom({ part }: WirePart): AssistantPart[] {
	switch (part.case) {
		case "text":
		case "thinking":
			return [{ type: part.case, text: part.value.text }];
		case "toolCall":
			return [{ type: "toolCall", call: toolCallFrom(part.value) }];
		case "image":
			return [{ type: "image", data: part.value.data, mimeType: part.value.mimeType }];
		default:
			return [];
	}
}
