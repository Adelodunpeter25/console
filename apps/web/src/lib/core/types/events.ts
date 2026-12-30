import { BusEventSchema, BusResetSchema } from "$lib/gen/console/v1/bus_pb";
import {
	AskQuestionRequestSchema,
	type ContextSnapshot as WireContext,
	ContextSnapshotSchema,
	ErrorPayloadSchema,
	ModelStreamPartSchema,
} from "$lib/gen/console/v1/event_pb";
import {
	AgentAssistantMessageSchema,
	AgentUserMessageSchema,
	ToolCallSchema,
	ToolResultSchema,
} from "$lib/gen/console/v1/message_pb";
import {
	BackgroundWorkSchema,
	QueuedPromptSchema,
	SubagentActivityEventSchema,
	SubagentEndEventSchema,
	SubagentStartEventSchema,
} from "$lib/gen/console/v1/session_pb";
import {
	type AssistantMessage,
	assistantMessageFrom,
	type BrowserAnnotation,
	type ImageAttachment,
	type ToolCall,
	type ToolResult,
	toolCallFrom,
	toolResultFrom,
	type UserMessage,
	userMessageFrom,
} from "./agent.ts";
import { decode, decodeList, jsonBytes } from "./common.ts";
import type { ThinkingLevel } from "./model.ts";
import {
	type BackgroundWork,
	type PendingQuestion,
	type QueuedPrompt,
	questionFrom,
	queuedPromptFrom,
} from "./session.ts";

export type RunPrompt = {
	prompt: string;
	contextFiles?: string[];
	modelId?: string;
	provider?: string;
	approvalMode?: string;
	thinkingLevel?: ThinkingLevel;
	attachments?: ImageAttachment[];
	annotations?: BrowserAnnotation[];
	/** Names the prompt across resends, so the server never starts it twice. */
	clientMessageId?: string;
};

/** Context-window use after a turn. */
export type ContextUsage = {
	usedTokens: number;
	contextWindow: number;
	percentUsed: number;
	thresholdRatio: number;
	modelId: string;
	provider: string;
	tone: string;
};

export const contextFrom = (context: WireContext): ContextUsage => ({
	usedTokens: context.usedTokens,
	contextWindow: context.contextWindow,
	percentUsed: context.percentUsed,
	thresholdRatio: context.thresholdRatio,
	modelId: context.modelId,
	provider: context.provider,
	tone: context.tone,
});

/** The largest tool result body the run stream sends whole. */
const LIVE_RESULT_PREVIEW_BYTES = 4096;

const WORK_EVENTS = [
	"backgroundWorkStarted",
	"backgroundWorkProgress",
	"backgroundWorkCompleted",
	"backgroundWorkFailed",
	"backgroundWorkCancelled",
];

export type ToolCallPreview = {
	id: string;
	name: string;
	label: string;
	kindFlags: number;
	icon?: string;
};

/** One frame of a run stream. */
export type RunEvent =
	| { type: "sessionStart"; elapsedMs?: number }
	| { type: "turnStart"; prompt: string; user?: UserMessage; source?: string; userMessageId?: string }
	| { type: "modelStreamStart" }
	| { type: "text"; text: string }
	| { type: "thinking"; text: string }
	| { type: "toolCallPreview"; call: ToolCallPreview }
	| {
			type: "modelStreamEnd";
			message?: AssistantMessage;
			/** The server left the text out because this connection already carried it. */
			textStreamed: boolean;
	  }
	| { type: "toolExecutionStart"; calls: ToolCall[] }
	| { type: "toolResults"; results: ToolResult[] }
	| { type: "askQuestion"; question: PendingQuestion }
	| { type: "questionResolved"; requestId: string }
	/** Frames were lost for good: the transcript has to be loaded again. */
	| { type: "streamReset" }
	/** The model's context was shortened; `summary` labels the turn that follows. */
	| { type: "compaction"; summary: string }
	| { type: "turnEnd" }
	| {
			type: "subagentStart";
			id: string;
			callId?: string;
			name: string;
			role: string;
			prompt: string;
	  }
	| {
			type: "subagentActivity";
			id: string;
			callId?: string;
			toolName?: string;
			args: unknown;
			status: string;
			error?: string;
	  }
	| { type: "subagentEnd"; id: string; status: string; summary?: string; error?: string }
	| { type: "backgroundWork"; work: BackgroundWork }
	/** Finished background work woke the chat; `message` labels the turn that follows. */
	| { type: "backgroundWorkContinue"; message: string }
	| { type: "sessionEnd" }
	| { type: "titleUpdated"; title: string }
	| { type: "approvalModeUpdated"; approvalMode: string }
	| { type: "error"; message: string }
	/** `drained` means the prompt started running, rather than being removed. */
	| { type: "queueUpdated"; queue: QueuedPrompt[]; drained: boolean }
	| { type: "context"; context: ContextUsage };

const optionalString = (value: unknown) => (typeof value === "string" ? value : undefined);

/** Decodes one frame's data; `undefined` for a type this client does not know. */
export function runEventFrom(data: string): RunEvent | undefined {
	const frame = JSON.parse(data);
	switch (frame.type) {
		case "sessionStart":
			return {
				type: "sessionStart",
				elapsedMs: typeof frame.elapsedMs === "number" ? frame.elapsedMs : undefined,
			};
		case "turnStart":
			return {
				type: "turnStart",
				prompt: optionalString(frame.prompt) ?? "",
				user: frame.userMessage
					? userMessageFrom(decode(AgentUserMessageSchema, frame.userMessage))
					: undefined,
				source: optionalString(frame.source),
				userMessageId: optionalString(frame.userMessageId),
			};
		case "modelStreamStart":
		case "streamReset":
		case "turnEnd":
		case "sessionEnd":
			return { type: frame.type };
		case "compaction":
			return { type: "compaction", summary: optionalString(frame.summary) ?? "" };
		case "modelStreamPart": {
			const { part } = decode(ModelStreamPartSchema, frame.part);
			if (part.case === "text" || part.case === "thinking") {
				return { type: part.case, text: part.value };
			}
			if (part.case !== "toolCall") return undefined;
			const { id, name, label, kindFlags, icon } = part.value;
			return {
				type: "toolCallPreview",
				call: { id, name, label: label ?? name, kindFlags: kindFlags ?? 0, icon },
			};
		}
		case "modelStreamEnd":
			return {
				type: "modelStreamEnd",
				message: frame.turn
					? assistantMessageFrom(decode(AgentAssistantMessageSchema, frame.turn))
					: undefined,
				textStreamed: frame.textStreamed === true,
			};
		case "toolExecutionStart":
			return {
				type: "toolExecutionStart",
				calls: decodeList(ToolCallSchema, frame.calls).map(toolCallFrom),
			};
		case "toolExecutionResult": {
			const result = toolResultFrom(decode(ToolResultSchema, frame.result));
			if (Number(frame.resultSize) > LIVE_RESULT_PREVIEW_BYTES) {
				result.omittedSize = Number(frame.resultSize);
				result.resultMessageId = optionalString(frame.resultMessageId);
			}
			return { type: "toolResults", results: [result] };
		}
		case "toolExecutionEnd":
			return {
				type: "toolResults",
				results: decodeList(ToolResultSchema, frame.results).map(toolResultFrom),
			};
		case "askQuestion":
			return {
				type: "askQuestion",
				question: questionFrom(decode(AskQuestionRequestSchema, frame.request)),
			};
		case "questionResolved":
			return {
				type: "questionResolved",
				requestId: optionalString(frame.requestId ?? frame.request_id) ?? "",
			};
		case "subagentStart": {
			const event = decode(SubagentStartEventSchema, frame);
			return {
				type: "subagentStart",
				id: event.subagentId,
				callId: event.parentToolCallId,
				name: event.name,
				role: event.role,
				prompt: event.prompt,
			};
		}
		case "subagentActivity": {
			const event = decode(SubagentActivityEventSchema, frame);
			return {
				type: "subagentActivity",
				id: event.subagentId,
				callId: event.toolCallId,
				toolName: event.toolName,
				args: jsonBytes(event.args),
				status: event.status,
				error: event.error,
			};
		}
		case "subagentEnd": {
			const event = decode(SubagentEndEventSchema, frame);
			return {
				type: "subagentEnd",
				id: event.subagentId,
				status: event.status,
				summary: event.summary,
				error: event.error,
			};
		}
		case "backgroundWorkContinue":
			return { type: "backgroundWorkContinue", message: optionalString(frame.message) ?? "" };
		case "sessionTitleUpdated":
			return { type: "titleUpdated", title: optionalString(frame.title) ?? "" };
		case "sessionApprovalModeUpdated":
			return {
				type: "approvalModeUpdated",
				approvalMode: optionalString(frame.approvalMode ?? frame.approval_mode) ?? "",
			};
		case "error":
			return { type: "error", message: decode(ErrorPayloadSchema, frame.error).message };
		case "queueUpdated":
			return {
				type: "queueUpdated",
				queue: decodeList(
					QueuedPromptSchema,
					frame.queuedPrompts ?? (frame.queuedPrompt ? [frame.queuedPrompt] : []),
				).map(queuedPromptFrom),
				drained: frame.drained === true,
			};
		case "contextUpdate":
			return {
				type: "context",
				context: contextFrom(decode(ContextSnapshotSchema, frame.context)),
			};
		default:
			return WORK_EVENTS.includes(frame.type)
				? { type: "backgroundWork", work: decode(BackgroundWorkSchema, frame.work) }
				: undefined;
	}
}

/** One change on a server, from its event bus. */
export type BusEvent = {
	type: "event";
	/** Exact, because a rounded cursor skips events or forces a reload. */
	seq: bigint;
	entity: string;
	id: string;
	op: string;
	/** Rises with every change to one entity while the server runs. */
	version: number;
	projectId?: string;
	/** The device that caused the change. */
	origin?: string;
	/** The changed entity as JSON, when the server sends it. */
	data?: string;
};

/** The cursor is out of range: refetch every list and go on from `seq`. */
export type BusReset = { type: "reset"; seq: bigint };

export type BusFrame = BusEvent | BusReset;

export function busFrameFrom(name: string, data: string): BusFrame | undefined {
	if (name === "reset") {
		return { type: "reset", seq: decode(BusResetSchema, JSON.parse(data)).seq };
	}
	if (name !== "bus" && name !== "message") return undefined;
	const event = decode(BusEventSchema, JSON.parse(data));
	return {
		type: "event",
		seq: event.seq,
		entity: event.entity,
		id: event.id,
		op: event.op,
		version: Number(event.version),
		projectId: event.projectId,
		origin: event.origin,
		data: event.data,
	};
}
