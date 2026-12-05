use console_proto::{BusEvent, BusReset};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../..")
            .join("proto/testdata/events")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("read {name}: {e}"))
}

#[test]
fn decodes_golden_event_fixture() {
    let msg: BusEvent =
        serde_json::from_str(fixture("event.json").trim()).expect("decode event fixture");
    // protojson writes int64 as a quoted string; pbjson parses it back.
    assert_eq!(msg.seq, 1042);
    assert_eq!(msg.version, 1754300000123);
    assert_eq!(msg.entity, "session");
    assert_eq!(msg.id, "sess_abc");
    assert_eq!(msg.op, "updated");
    assert_eq!(msg.project_id.as_deref(), Some("proj_1"));
    assert_eq!(msg.origin.as_deref(), Some("dev_desktop"));
    assert_eq!(msg.data.as_deref(), Some(r#"{"title":"Fix login"}"#));
}

#[test]
fn absent_optionals_stay_unset() {
    let msg: BusEvent =
        serde_json::from_str(fixture("event_created.json").trim()).expect("decode created fixture");
    assert_eq!(msg.seq, 1043);
    assert_eq!(msg.entity, "message");
    assert_eq!(msg.op, "created");
    assert!(msg.project_id.is_none());
    assert!(msg.origin.is_none());
    assert!(msg.data.is_none());
}

#[test]
fn decodes_golden_reset_fixture() {
    let msg: BusReset =
        serde_json::from_str(fixture("reset.json").trim()).expect("decode reset fixture");
    assert_eq!(msg.seq, 77);
}

#[test]
fn serializes_camel_case() {
    let raw = serde_json::to_string(&BusEvent {
        seq: 1,
        entity: "session".into(),
        id: "s1".into(),
        op: "created".into(),
        version: 2,
        project_id: Some("p1".into()),
        origin: None,
        data: None,
    })
    .expect("encode event");
    assert!(
        raw.contains("\"projectId\":\"p1\""),
        "unexpected encoding: {raw}"
    );
    assert!(
        raw.contains("\"seq\":\"1\""),
        "int64 must encode as a string: {raw}"
    );
    assert!(
        !raw.contains("origin"),
        "unset optionals must be omitted: {raw}"
    );
}
