use console_proto::{
    LinkedPullRequest, LinkedSession, MergePullRequestResponse, PullRequestDetail,
    PullRequestFileDiffResponse, PullRequestFilesResponse, PullRequestListResponse,
    PullRequestSummary,
};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../..")
            .join("proto/testdata/pull_requests")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("read {name}: {e}"))
}

#[test]
fn decodes_golden_summary_fixture() {
    let msg: PullRequestSummary =
        serde_json::from_str(fixture("summary.json").trim()).expect("decode summary fixture");
    assert_eq!(msg.number, 12);
    assert_eq!(msg.repo_owner, "octo");
    assert_eq!(msg.additions, Some(42));
}

#[test]
fn decodes_golden_detail_fixture() {
    let msg: PullRequestDetail =
        serde_json::from_str(fixture("detail.json").trim()).expect("decode detail fixture");
    assert!(msg.summary.is_some());
}

#[test]
fn decodes_golden_files_fixture() {
    let msg: PullRequestFilesResponse =
        serde_json::from_str(fixture("files.json").trim()).expect("decode files fixture");
    assert_eq!(msg.files.len(), 2);
    assert_eq!(msg.files[0].filename, "src/retry.go");
    assert_eq!(msg.files[0].icon_key.as_deref(), Some("go"));
    assert_eq!(msg.files[1].icon_key.as_deref(), Some("image"));
    assert!(!msg.has_more);
    assert!(msg.cursor.is_empty());
}

#[test]
fn decodes_golden_file_diff_fixture() {
    let msg: PullRequestFileDiffResponse =
        serde_json::from_str(fixture("file_diff.json").trim()).expect("decode file diff fixture");
    assert_eq!(msg.filename, "src/retry.go");
    let parsed = msg.parsed_diff.as_ref().expect("parsed diff present");
    assert_eq!(parsed.lines.len(), 3);
    assert_eq!(parsed.added, 1);
    assert_eq!(parsed.removed, 1);
}

#[test]
fn decodes_golden_list_fixture() {
    let msg: PullRequestListResponse =
        serde_json::from_str(fixture("list.json").trim()).expect("decode list fixture");
    assert_eq!(msg.pull_requests.len(), 2);
    assert_eq!(msg.pull_requests[0].number, 12);
    assert!(msg.has_more);
    assert_eq!(msg.cursor, "cur-2");
}

#[test]
fn decodes_golden_link_fixture() {
    let raw = fixture("linked_pull_request.json");
    let pr: LinkedPullRequest = serde_json::from_str(raw.trim()).expect("decode linked PR fixture");
    assert_eq!(pr.repo_owner, "octo");
    assert_eq!(pr.number, 12);
    assert_eq!(pr.source, "branch");
    assert_eq!(pr.summary.unwrap().title, "Add retry");
    let session: LinkedSession = serde_json::from_str(fixture("linked_session.json").trim())
        .expect("decode linked session fixture");
    assert_eq!(session.id, "s-1");
    assert_eq!(session.settled_at, Some(1780000000000));
}

#[test]
fn decodes_golden_summary_cross_repository_fixture() {
    let msg: PullRequestSummary =
        serde_json::from_str(fixture("summary.json").trim()).expect("decode summary fixture");
    assert!(msg.is_cross_repository);
}

#[test]
fn decodes_golden_merge_response_fixture() {
    let msg: MergePullRequestResponse =
        serde_json::from_str(fixture("merge_response.json").trim())
            .expect("decode merge response fixture");
    assert_eq!(msg.method, "squash");
    assert!(msg.branch_deleted);
}