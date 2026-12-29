import { expect, test } from "vitest";
import { runEventFrom } from "../src/lib/core/types/events.ts";
import { fixture } from "./fixture.ts";

const decode = (name: string) => runEventFrom(JSON.stringify(fixture(`event/${name}`)));

test("decodes the golden stream parts", () => {
	expect(decode("stream_part_text.json")).toMatchObject({ type: "text" });
	expect(decode("stream_part_thinking.json")).toMatchObject({ type: "thinking" });
	expect(decode("stream_part_tool_call.json")).toMatchObject({ type: "toolCallPreview" });
});

test("decodes the golden closing frame", () => {
	expect(decode("model_stream_end.json")).toMatchObject({
		type: "modelStreamEnd",
		textStreamed: false,
		message: {
			id: "a1",
			stopReason: "end_turn",
			parts: [
				{ type: "text", text: "hi" },
				{ type: "toolCall", call: { id: "c1", name: "sh", arguments: { cmd: "ls" } } },
			],
		},
	});
});

test("decodes the golden tool frames", () => {
	expect(decode("tool_execution_start.json")).toMatchObject({
		type: "toolExecutionStart",
		calls: [
			{ id: "c1", label: "Run Command", icon: "terminal", kindFlags: 0 },
			{ id: "c2", label: "Read File", icon: "file", kindFlags: 12 },
		],
	});
	expect(decode("tool_execution_result.json")).toMatchObject({
		type: "toolResults",
		results: [{ toolCallId: "c1", content: "ok", isError: false, omittedSize: 0 }],
	});
	expect(decode("tool_execution_result_visual.json")).toMatchObject({ type: "toolResults" });
	expect(decode("tool_execution_end.json")).toMatchObject({ type: "toolResults" });
});

test("decodes the golden question", () => {
	expect(decode("ask_question.json")).toEqual({
		type: "askQuestion",
		question: {
			requestId: "r1",
			question: "q?",
			options: ["a", "b"],
			isMultiSelect: true,
			skippable: false,
			batchId: "b1",
		},
	});
});

test("decodes the golden subagent, context, compaction and error frames", () => {
	expect(decode("subagent_start.json")).toMatchObject({ type: "subagentStart" });
	expect(decode("subagent_activity.json")).toMatchObject({ type: "subagentActivity" });
	expect(decode("subagent_end.json")).toMatchObject({ type: "subagentEnd" });
	expect(decode("context_update.json")).toMatchObject({ type: "context" });
	expect(decode("compaction.json")).toEqual({
		type: "compaction",
		summary: "Context compacted · 487k → 79k tokens",
	});
	expect(decode("error.json")).toMatchObject({ type: "error" });
});
