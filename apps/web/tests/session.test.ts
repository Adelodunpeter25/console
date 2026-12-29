import { expect, test } from "vitest";
import { decode, decodeList } from "$lib/core/types/common.ts";
import { bootstrapFrom, fileChangeFrom, sessionHeaderFrom } from "$lib/core/types/session.ts";
import {
	SessionBootstrapResponseSchema,
	SessionFileChangeSchema,
	SessionHeaderSchema,
	SessionListItemSchema,
} from "$lib/gen/console/v1/session_pb";
import { fixture } from "./fixture.ts";

test("decodes the golden session list", () => {
	const [item] = decodeList(SessionListItemSchema, fixture("session/list.json"));
	expect(item.id).toBe("s1");
	expect(item.title).toBe("Demo");
	expect(item.projectId).toBe("p1");
	expect(item.updatedAt).toBe(1700000000001n);
	expect(item.worktree?.branch).toBe("feat");
	expect(item.snoozedUntil).toBeUndefined();
});

test("decodes the golden session headers", () => {
	const header = (name: string) =>
		sessionHeaderFrom(decode(SessionHeaderSchema, fixture(`session/${name}`)));
	expect(header("header.json").id).toBeTruthy();
	expect(header("header_snoozed.json").snoozedUntil).toBeTypeOf("number");
	expect(header("header_settled.json").settledAt).toBeTypeOf("number");
	expect(header("header_unread.json").unread).toBe(true);
	expect(header("header_box.json").box?.name).toBeTruthy();
	expect(header("header.json").snoozedUntil).toBeUndefined();
});

test("decodes a session that another one started", () => {
	for (const schema of [SessionHeaderSchema, SessionListItemSchema]) {
		expect(decode(schema, fixture("session/header_child.json"))).toMatchObject({
			parentSessionId: "s0",
			temporary: true,
			conductor: true,
		});
	}
});

test("decodes the golden changes and bootstrap", () => {
	const [change] = decodeList(SessionFileChangeSchema, fixture("session/changes.json")).map(
		fileChangeFrom,
	);
	expect(change).toMatchObject({ path: "src/a.ts", additions: 10, iconKey: "typescript" });
	const page = bootstrapFrom(
		decode(SessionBootstrapResponseSchema, fixture("session/bootstrap_delta.json")),
	);
	expect(page.changesPartial).toBe(true);
	expect(page.turns[0].run?.events[0]).toMatchObject({
		type: "toolCall",
		call: { argumentsMessageId: "msg_2" },
	});
});
