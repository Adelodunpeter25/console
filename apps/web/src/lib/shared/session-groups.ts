/** Splits items into active, settled (latest first) and snoozed (soonest to return first). */
export function partitionSessions<T extends { settledAt?: number; snoozedUntil?: number }>(
	items: readonly T[],
	isSnoozed: (item: T) => boolean,
) {
	const active: T[] = [];
	const settled: T[] = [];
	const snoozed: T[] = [];
	for (const item of items) {
		if (item.settledAt !== undefined) settled.push(item);
		else if (isSnoozed(item)) snoozed.push(item);
		else active.push(item);
	}
	settled.sort((a, b) => (b.settledAt ?? 0) - (a.settledAt ?? 0));
	snoozed.sort((a, b) => (a.snoozedUntil ?? 0) - (b.snoozedUntil ?? 0));
	return { active, settled, snoozed };
}

/**
 * Buckets items by project, newest project first and items without one last,
 * with each bucket sorted most recent first.
 */
export function groupByProject<T>(
	items: readonly T[],
	projectKey: (item: T) => string | undefined,
	timestamp: (item: T) => number,
	projectCreatedAt: (id: string) => number,
): { projectId: string | undefined; items: T[] }[] {
	const buckets = new Map<string | undefined, T[]>();
	for (const item of items) {
		const key = projectKey(item);
		const bucket = buckets.get(key);
		if (bucket) bucket.push(item);
		else buckets.set(key, [item]);
	}
	return [...buckets]
		.map(([projectId, bucket]) => ({
			projectId,
			items: bucket.sort((a, b) => timestamp(b) - timestamp(a)),
		}))
		.sort((a, b) => {
			if (a.projectId === undefined) return 1;
			if (b.projectId === undefined) return -1;
			const age = projectCreatedAt(b.projectId) - projectCreatedAt(a.projectId);
			return age || (a.projectId < b.projectId ? -1 : 1);
		});
}

export type RowStatus =
	| "running"
	| "needs_attention"
	| "snoozed"
	/** A run finished after the chat was last shown. */
	| "unread"
	/** Finished and already seen. */
	| "done"
	/** Never run, or idle. */
	| "quiet";

/** Local run and prompt state for one row; `startedAt` is in milliseconds. */
export type RowActivity = { kind: "working"; startedAt: number } | { kind: "waiting" };

/**
 * The server status covers runs this client did not start; the explicit inputs
 * cover the time before the server's own status arrives.
 */
export function rowActivity(
	session: { status: string; updatedAt: number },
	runningSince: number | undefined,
	isWaiting: boolean,
): RowActivity | undefined {
	if (isWaiting || session.status === "needs_attention") return { kind: "waiting" };
	if (runningSince !== undefined) return { kind: "working", startedAt: runningSince };
	if (session.status === "working") return { kind: "working", startedAt: session.updatedAt };
	return undefined;
}

/**
 * Local state outranks the server's value, which lags until the next event.
 * The server keeps a run active while a question is open, so waiting must win
 * over working.
 */
export function resolveRowStatus(
	activity: RowActivity | undefined,
	serverValue: string,
	snoozed: boolean,
): RowStatus {
	if (snoozed) return "snoozed";
	if (activity) return activity.kind === "waiting" ? "needs_attention" : "running";
	return rowStatusFromServer(serverValue);
}

export function rowStatusFromServer(value: string): RowStatus {
	switch (normalized(value)) {
		case "running":
		case "working":
			return "running";
		case "needs_attention":
		case "attention":
		case "waiting":
			return "needs_attention";
		case "snoozed":
			return "snoozed";
		case "unread":
			return "unread";
		case "done":
		case "completed":
		case "settled":
			return "done";
		default:
			return "quiet";
	}
}

export type ReadAction = "mark_read" | "mark_unread";

/** The read-state entry a row's menu offers; the server hides it while a write would be refused. */
export function readAction(value: string | undefined): ReadAction | undefined {
	const action = value === undefined ? "" : normalized(value);
	return action === "mark_read" || action === "mark_unread" ? action : undefined;
}

const normalized = (value: string) =>
	value
		.toLowerCase()
		.replace(/[^a-z0-9]/gu, "_")
		.replace(/^_+|_+$/g, "");

const GENERIC_TITLES = new Set([
	"",
	"New Session",
	"New mobile session",
	"New Chat",
	"New chat",
	"Untitled",
]);

/** The chat still has its placeholder title while the server writes a real one. */
export function titleIsPending(
	session: { titlePending: boolean; title: string },
	activity: RowActivity | undefined,
) {
	return session.titlePending || (!!activity && GENERIC_TITLES.has(session.title.trim()));
}
