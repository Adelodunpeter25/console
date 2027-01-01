import { expect, test } from "vitest";
import { decode } from "$lib/core/types/common.ts";
import {
	MergePullRequestResponseSchema,
	PullRequestDetailSchema,
	PullRequestSummarySchema,
} from "$lib/gen/console/v1/pull_requests_pb";
import { fixture } from "./fixture.ts";

test("decodes the golden pull-request summary", () => {
	const summary = decode(PullRequestSummarySchema, fixture("pull_requests/summary.json"));
	expect(summary.number).toBe(12);
	expect(summary.repoOwner).toBe("octo");
	expect(summary.isCrossRepository).toBe(true);
});

test("decodes the golden pull-request detail", () => {
	const detail = decode(PullRequestDetailSchema, fixture("pull_requests/detail.json"));
	expect(detail.summary?.number).toBe(12);
	expect(detail.summary?.isCrossRepository).toBe(true);
});

test("decodes the golden merge response", () => {
	const resp = decode(MergePullRequestResponseSchema, fixture("pull_requests/merge_response.json"));
	expect(resp.mergedSha).toBe("deadbeef99");
	expect(resp.branchDeleted).toBe(true);
});
