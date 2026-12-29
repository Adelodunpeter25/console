import { toJson } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { ChatDraftSchema, PutDraftResponseSchema } from "../src/lib/gen/console/v1/draft_pb";
import { decode } from "../src/lib/core/types/common.ts";
import { draftFrom, draftToWire } from "../src/lib/core/types/draft.ts";
import { fixture } from "./fixture.ts";

const golden = fixture("drafts/put_response.json");

test("decodes the golden draft", () => {
	const reply = decode(PutDraftResponseSchema, golden);
	expect(reply.applied).toBe(true);
	expect(reply.draft?.floating?.branchMode).toBe("new_worktree");
	const draft = reply.draft && draftFrom(reply.draft);
	expect(draft?.updatedAt).toBe(1700000000000);
	expect(draft?.mentions).toEqual([
		{ start: 7, end: 16, path: "/repo/src/a.rs", label: "@src/a.rs" },
	]);
	expect(draft?.comments[0].startLine).toBe(3);
});

test("encodes the golden draft back to the same JSON", () => {
	const { floating: _floating, ...own } = golden.draft;
	const draft = draftFrom(decode(ChatDraftSchema, own));
	expect(toJson(ChatDraftSchema, draftToWire("s1", draft))).toEqual(own);
});
