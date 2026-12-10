use console_proto::{
    PullRequestDetail, PullRequestFilesResponse, PullRequestListResponse, PullRequestSummary,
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
    assert!(!msg.has_more);
    assert!(msg.cursor.is_empty());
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
