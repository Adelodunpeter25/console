import { fromJson } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { SessionListItemSchema } from "../src/lib/gen/console/v1/session_pb";
import { fixture } from "./fixture.ts";

const lenient = { ignoreUnknownFields: true };

test("decodes the golden session list", () => {
	const [item] = fixture("session/list.json").map((row: never) =>
		fromJson(SessionListItemSchema, row, lenient),
	);
	expect(item.id).toBe("s1");
	expect(item.title).toBe("Demo");
	expect(item.projectId).toBe("p1");
	expect(item.updatedAt).toBe(1700000000001n);
	expect(item.worktree?.branch).toBe("feat");
	expect(item.snoozedUntil).toBeUndefined();
});
