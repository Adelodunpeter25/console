export type ChangeSummary = { files: number; additions: number; deletions: number };

/** Whole-session totals: each path counts once, but every row's churn is summed. */
export function changeSummary(
	rows: readonly { path: string; additions: number; deletions: number }[],
): ChangeSummary {
	const total = { files: new Set(rows.map((row) => row.path)).size, additions: 0, deletions: 0 };
	for (const row of rows) {
		total.additions += row.additions;
		total.deletions += row.deletions;
	}
	return total;
}
