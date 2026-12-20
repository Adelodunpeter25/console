use console_proto::{SessionHeader, SessionSnoozeResponse};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../..")
            .join("proto/testdata/session")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("read {name}: {e}"))
}

#[test]
fn decodes_golden_snoozed_header_fixture() {
    let msg: SessionHeader =
        serde_json::from_str(fixture("header_snoozed.json").trim()).expect("decode header");
    assert_eq!(msg.snoozed_until, Some(1700003600000));
    assert_eq!(msg.row_status, "snoozed");
}

#[test]
fn decodes_golden_snooze_fixtures() {
    let snoozed: SessionSnoozeResponse =
        serde_json::from_str(fixture("snooze.json").trim()).expect("snooze");
    assert!(snoozed.snoozed);
    assert_eq!(snoozed.snoozed_until, Some(1700003600000));
    let unsnoozed: SessionSnoozeResponse =
        serde_json::from_str(fixture("unsnooze.json").trim()).expect("unsnooze");
    assert!(!unsnoozed.snoozed);
    assert_eq!(unsnoozed.snoozed_until, None);
}
