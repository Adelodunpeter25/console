package run

// The compaction divider intentionally shows no token counts: at compaction
// time the new prompt has not been sent yet, so any "after" number would be an
// estimate that changes on the next turn. The Context panel shows the real,
// provider-reported size. Counts stay in the "compaction applied" log line.
var compactionLabelText = "Context compacted"
