import { DiffLineKind, type ParsedDiff } from "$lib/gen/console/v1/diff_pb";

export type DiffRow = { kind: "context" | "added" | "removed"; text: string; oldNo: number; newNo: number };

export const diffRows = (diff: ParsedDiff): DiffRow[] =>
	diff.lines.map(({ kind, text, oldNo, newNo }) => ({
		kind: kind === DiffLineKind.ADDED ? "added" : kind === DiffLineKind.REMOVED ? "removed" : "context",
		text,
		oldNo,
		newNo,
	}));
