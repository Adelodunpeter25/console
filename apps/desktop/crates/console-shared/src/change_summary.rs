//! Whole-session change totals, one entry per distinct path.

use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangeSummary {
    pub files: u32,
    pub additions: u64,
    pub deletions: u64,
}

/// Count each path once, but sum every row's churn. Rows are matched by
/// position and arrays of different lengths are read only up to the shortest.
pub fn from_rows(paths: &[&str], additions: &[u32], deletions: &[u32]) -> ChangeSummary {
    let mut seen = HashSet::new();
    let mut summary = ChangeSummary::default();
    for i in 0..paths.len().min(additions.len()).min(deletions.len()) {
        if seen.insert(paths[i]) {
            summary.files += 1;
        }
        summary.additions += additions[i] as u64;
        summary.deletions += deletions[i] as u64;
    }
    summary
}
