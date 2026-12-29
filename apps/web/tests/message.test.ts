import { fromJson } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { AgentMessageSchema } from "../src/lib/gen/console/v1/message_pb";
import { fixture } from "./fixture.ts";

const decode = (name: string) => fromJson(AgentMessageSchema, fixture(`message/${name}`)).message;
const json = (bytes?: Uint8Array) => JSON.parse(new TextDecoder().decode(bytes));

test("decodes the golden user message", () => {
	const message = decode("user.json");
	if (message.case !== "user") throw new Error("not a user message");
	expect(message.value.content).toBe("Hello");
	expect(message.value.contextFiles).toEqual(["/a.ts"]);
	expect(message.value.attachments[0].mimeType).toBe("image/png");
	expect(message.value.sourceProvider).toBe("claude");
	expect(message.value.displayText).toBeUndefined();
});

test("decodes the golden assistant message", () => {
	const message = decode("assistant.json");
	if (message.case !== "assistant") throw new Error("not an assistant message");
	const [text, thinking, call] = message.value.content.map(({ part }) => part);
	expect(text.case === "text" && text.value.text).toBe("Hi");
	expect(thinking.case === "thinking" && thinking.value.text).toBe("hmm");
	if (call.case !== "toolCall") throw new Error("not a tool call");
	expect(json(call.value.arguments)).toEqual({ path: "/a" });
	expect(call.value.kindFlags).toBe(12);
	expect(message.value.usage?.cacheRead).toBe(200);
});

test("decodes the golden tool results", () => {
	const plain = decode("toolresult.json");
	if (plain.case !== "toolResult") throw new Error("not a tool result");
	expect(json(plain.value.results[0].content)).toEqual({ ok: true });
	const visual = decode("toolresult_visual.json");
	if (visual.case !== "toolResult") throw new Error("not a tool result");
	expect(json(visual.value.results[0].visual?.spec).title).toBe("Weekly signups");
	const app = decode("toolresult_mcp_app.json");
	if (app.case !== "toolResult") throw new Error("not a tool result");
	expect(app.value.results[0].mcpApp?.resourceUri).toBe("ui://weather/forecast");
	expect(json(app.value.results[0].mcpApp?.toolInput)).toEqual({ city: "Lagos" });
});
