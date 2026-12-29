import { expect, test } from "vitest";
import {
	AssistFileSearchResponseSchema,
	SlashCommandInfoSchema,
} from "../src/lib/gen/console/v1/assist_pb";
import { decode, decodeList } from "../src/lib/core/types/common.ts";
import { fixture } from "./fixture.ts";

test("decodes the golden command list", () => {
	const [builtin, skill] = decodeList(SlashCommandInfoSchema, fixture("assist/commands.json"));
	expect(builtin.name).toBe("computer-use");
	expect(builtin.builtin).toBe(true);
	expect(skill.builtin).toBe(false);
});

test("decodes the golden file search", () => {
	const reply = decode(AssistFileSearchResponseSchema, fixture("assist/search.json"));
	expect(reply.query).toBe("DiffView");
	expect(reply.items[0].absolutePath).toBe("/p/src/DiffView.kt");
	expect(reply.items[1].isDir).toBe(true);
	const empty = decode(AssistFileSearchResponseSchema, fixture("assist/search_empty_query.json"));
	expect(empty.query).toBe("");
});
