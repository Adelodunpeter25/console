import { expect, test } from "vitest";
import { notificationFrom } from "../src/lib/core/types/notification.ts";
import { fixture } from "./fixture.ts";

const decode = (name: string) => notificationFrom(JSON.stringify(fixture(`notification/${name}`)));

test("decodes the golden notifications", () => {
	expect(decode("attention.json")).toEqual({
		kind: "needs_attention",
		sessionId: "s1",
		title: "Needs Attention",
		subtitle: "Fix the parser",
		body: "Which file should I edit?",
		items: [],
	});
	expect(decode("done.json").kind).toBe("done");
	expect(decode("suggestions.json").items).toEqual(["Run the tests", "Commit this"]);
});
