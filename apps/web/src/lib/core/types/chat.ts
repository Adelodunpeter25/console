import { toMillis } from "../../shared/time.ts";
import {
	type RunActivityEvent,
	RunStatus as WireRunStatus,
	type TranscriptTurn,
} from "../../gen/console/v1/message_pb";
import {
	type AssistantMessage,
	assistantMessageFrom,
	type ToolCall,
	type ToolResult,
	toolCallFrom,
	toolResultFrom,
	type UserMessage,
	userMessageFrom,
} from "./agent.ts";

/** One step of a run, in the order it happened. */
export type ActivityEvent =
	| { type: "thinking"; id: string; text: string }
	| { type: "text"; id: string; text: string }
	| { type: "toolCall"; id: string; call: ToolCall; result?: ToolResult };

export type RunStatus = "working" | "completed" | "aborted" | "error";

export type TurnRun = {
	id: string;
	status: RunStatus;
	startedAt?: number;
	/** 0 while the run is working. */
	elapsedMs: number;
	events: ActivityEvent[];
};

/** A prompt, or a wake with no prompt, with everything the agent did about it. */
export type Turn = {
	/** Empty until the server has stored the turn. */
	id: string;
	createdAt?: number;
	user?: UserMessage;
	/** Set when finished background work, not a person, started the turn. */
	wakeLabel?: string;
	run?: TurnRun;
	responses: AssistantMessage[];
};

const STATUS: Record<WireRunStatus, RunStatus> = {
	[WireRunStatus.UNSPECIFIED]: "completed",
	[WireRunStatus.WORKING]: "working",
	[WireRunStatus.COMPLETED]: "completed",
	[WireRunStatus.ABORTED]: "aborted",
	[WireRunStatus.ERROR]: "error",
};

export function turnFrom(turn: TranscriptTurn): Turn {
	const { run, userMessage } = turn;
	return {
		id: turn.id,
		createdAt: toMillis(Number(turn.createdAt)),
		user:
			userMessage?.message.case === "user"
				? userMessageFrom(userMessage.message.value, {
						id: userMessage.id,
						createdAt:
							userMessage.createdAt === undefined
								? undefined
								: toMillis(Number(userMessage.createdAt)),
					})
				: undefined,
		wakeLabel: turn.wakeLabel,
		run: run && {
			id: run.runId,
			status: STATUS[run.status] ?? "completed",
			startedAt: toMillis(Number(run.startedAt)),
			elapsedMs: Number(run.elapsedMs),
			events: run.events.flatMap(activityFrom),
		},
		responses: turn.responses.flatMap(({ message, createdAt }) =>
			message.case === "assistant" ? [assistantMessageFrom(message.value, createdAt)] : [],
		),
	};
}

function activityFrom({ id, event }: RunActivityEvent): ActivityEvent[] {
	if (event.case === "thinking" || event.case === "text") {
		return [{ type: event.case, id, text: event.value }];
	}
	if (event.case !== "toolCall" || !event.value.call) return [];
	const wire = event.value;
	const call = toolCallFrom(event.value.call);
	if (wire.argumentsSize > 0) call.argumentsMessageId = wire.callMessageId;
	const result = wire.result && toolResultFrom(wire.result);
	if (result && wire.resultSize > 0) {
		result.omittedSize = wire.resultSize;
		result.resultMessageId = wire.resultMessageId || undefined;
	}
	return [{ type: "toolCall", id, call, result }];
}
