//! The list's filter choices. Scope, state and draft are sent to the server;
//! checks and review narrow what came back.

use serde::{Deserialize, Serialize};

/// What the page keeps between launches, saved as one JSON value so a new
/// filter is one more field rather than one more storage key.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestFilters {
    pub scope: Scope,
    pub state: StateFilter,
    pub draft: DraftFilter,
    pub checks: ChecksFilter,
    pub review: ReviewFilter,
    pub project_id: Option<String>,
}

impl Default for PullRequestFilters {
    fn default() -> Self {
        Self {
            scope: Scope::Mine,
            state: StateFilter::Open,
            draft: DraftFilter::All,
            checks: ChecksFilter::Any,
            review: ReviewFilter::Any,
            project_id: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Scope {
    Mine,
    Review,
    Project,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Mine, Scope::Review, Scope::Project];

    pub fn wire(self) -> &'static str {
        match self {
            Scope::Mine => "mine",
            Scope::Review => "review",
            Scope::Project => "repo",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Scope::Mine => "Mine",
            Scope::Review => "Review requested",
            Scope::Project => "Project",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum StateFilter {
    Open,
    Closed,
    Merged,
}

impl StateFilter {
    pub const ALL: [StateFilter; 3] = [StateFilter::Open, StateFilter::Closed, StateFilter::Merged];

    pub fn wire(self) -> &'static str {
        match self {
            StateFilter::Open => "open",
            StateFilter::Closed => "closed",
            StateFilter::Merged => "merged",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StateFilter::Open => "Open",
            StateFilter::Closed => "Closed",
            StateFilter::Merged => "Merged",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum DraftFilter {
    All,
    Drafts,
    Ready,
}

impl DraftFilter {
    pub const ALL: [DraftFilter; 3] = [DraftFilter::All, DraftFilter::Drafts, DraftFilter::Ready];

    pub fn wire(self) -> Option<bool> {
        match self {
            DraftFilter::All => None,
            DraftFilter::Drafts => Some(true),
            DraftFilter::Ready => Some(false),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DraftFilter::All => "All PRs",
            DraftFilter::Drafts => "Drafts",
            DraftFilter::Ready => "Ready",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ChecksFilter {
    Any,
    Passing,
    Failing,
    Pending,
}

impl ChecksFilter {
    pub const ALL: [ChecksFilter; 4] = [
        ChecksFilter::Any,
        ChecksFilter::Passing,
        ChecksFilter::Failing,
        ChecksFilter::Pending,
    ];

    pub fn wire(self) -> Option<&'static str> {
        match self {
            ChecksFilter::Any => None,
            ChecksFilter::Passing => Some("passing"),
            ChecksFilter::Failing => Some("failing"),
            ChecksFilter::Pending => Some("pending"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ChecksFilter::Any => "Any checks",
            ChecksFilter::Passing => "Checks passing",
            ChecksFilter::Failing => "Checks failing",
            ChecksFilter::Pending => "Checks running",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ReviewFilter {
    Any,
    Approved,
    Changes,
    Required,
}

impl ReviewFilter {
    pub const ALL: [ReviewFilter; 4] = [
        ReviewFilter::Any,
        ReviewFilter::Approved,
        ReviewFilter::Changes,
        ReviewFilter::Required,
    ];

    pub fn wire(self) -> Option<&'static str> {
        match self {
            ReviewFilter::Any => None,
            ReviewFilter::Approved => Some("APPROVED"),
            ReviewFilter::Changes => Some("CHANGES_REQUESTED"),
            ReviewFilter::Required => Some("REVIEW_REQUIRED"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReviewFilter::Any => "Any review",
            ReviewFilter::Approved => "Approved",
            ReviewFilter::Changes => "Changes requested",
            ReviewFilter::Required => "Review required",
        }
    }
}
