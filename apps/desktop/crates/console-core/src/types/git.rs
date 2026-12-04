// Canonical wire types from the shared protobuf schema
// (proto/console/v1/git.proto): status codes stay plain strings, numstat
// counts narrow to u32 so they stay JSON numbers.
//
// The summary counters lived on the hand-written struct as inherent methods;
// generated types are foreign so they move to GitStatusSummaryExt,
// re-exported alongside the types.
pub use console_proto::{
    GitBranchInfo, GitBranchesResponse, GitCheckoutRequest, GitCheckoutResponse, GitCommit,
    GitCommitFilesResponse, GitCommitsResponse, GitDiffResponse, GitFileEntry, GitStatusSummary,
};

/// Commits per page. Matches the mobile client so both ask for the same
/// windows and the server's cache is shared between them.
pub const COMMIT_PAGE_SIZE: usize = 50;

/// The status letter a git entry draws, in the shared vocabulary (M/A/D/R).
///
/// Session changes carried words ("modified"), git carries letters.
/// Normalising here rather than at the renderer keeps one vocabulary in the
/// view: a `match` with two spellings rendering `?` on drift is exactly the
/// bug this avoids.
pub fn git_status_letter(status: &str) -> &'static str {
    match status {
        "M" | "modified" => "M",
        "A" | "added" => "A",
        "D" | "deleted" => "D",
        "R" | "renamed" => "R",
        "C" | "copied" => "C",
        "U" | "unmerged" => "U",
        "?" => "?",
        _ => "M",
    }
}
/// One changed file, ready to render.
///
/// Git reports absolute paths; `rel` is the same path made repo-relative, which
/// is what the row shows and sorts by. Shared by the review tab and anything
/// else that lists changes, so the display rules live in one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangesRow {
    pub path: String,
    pub rel: String,
    pub name: String,
    pub status: &'static str,
    pub additions: u32,
    pub deletions: u32,
    /// The file's patch, filled in when its row expands. Empty until then:
    /// expanded rows in the review tab are the only consumer.
    pub diff_text: Option<String>,
}

impl ChangesRow {
    pub fn key(&self) -> String {
        format!("file:{}", self.path)
    }
}

/// Map git entries to rows, making each path repo-relative.
///
/// A pure rename carries no counts; they stay 0 and the badge reports them,
/// because a row with no numbers at all reads as "not loaded" rather than
/// "unchanged".
pub fn git_change_rows(files: &[GitFileEntry], repo_path: Option<&str>) -> Vec<ChangesRow> {
    files
        .iter()
        .map(|f| {
            let rel = match repo_path {
                Some(root) if !root.is_empty() => f
                    .path
                    .strip_prefix(&format!("{root}/"))
                    .unwrap_or(&f.path)
                    .to_string(),
                _ => f.path.clone(),
            };
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
            ChangesRow {
                path: f.path.clone(),
                rel,
                name,
                status: git_status_letter(&f.status),
                additions: f.additions.unwrap_or(0),
                deletions: f.deletions.unwrap_or(0),
                diff_text: None,
            }
        })
        .collect()
}

pub trait GitStatusSummaryExt {
    fn modified_count(&self) -> usize;
    fn staged_count(&self) -> usize;
    fn untracked_count(&self) -> usize;
    fn is_clean(&self) -> bool;
}

impl GitStatusSummaryExt for GitStatusSummary {
    fn modified_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.status == "M" && !f.staged)
            .count()
    }
    fn staged_count(&self) -> usize {
        self.files.iter().filter(|f| f.staged).count()
    }
    fn untracked_count(&self) -> usize {
        self.files.iter().filter(|f| f.status == "?").count()
    }
    fn is_clean(&self) -> bool {
        self.clean
    }
}
