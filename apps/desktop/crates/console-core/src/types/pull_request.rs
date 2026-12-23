//! Pull request models.
//!
//! Canonical wire types from the shared protobuf schema
//! (proto/console/v1/pull_requests.proto). The server owns every presentation
//! field (status label, merge readiness), so clients only render them.
pub use console_proto::{
    LinkedPullRequest, LinkedSession, MergePullRequestResponse, PullRequestCheck,
    PullRequestComment, PullRequestCommit, PullRequestDetail, PullRequestFile,
    PullRequestFileDiffResponse, PullRequestFilesResponse, PullRequestListResponse,
    PullRequestReview, PullRequestSummary, SessionPullRequestsResponse,
};
