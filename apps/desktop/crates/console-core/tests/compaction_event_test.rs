use console_core::types::events::AgentSessionEvent;
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../..")
            .join("proto/testdata/event")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("read {name}: {e}"))
}

/// The server sends `originalMessageCount`; the enum's `rename_all` renames
/// variants, not fields, so the Compaction arm must declare the rename itself.
/// Before that fix the whole frame failed to deserialize.
#[test]
fn decodes_golden_compaction_frame() {
    let event: AgentSessionEvent =
        serde_json::from_str(fixture("compaction.json").trim()).expect("decode compaction");
    match event {
        AgentSessionEvent::Compaction {
            summary,
            original_message_count,
        } => {
            assert_eq!(summary, "Context compacted · 487k → 79k tokens");
            assert_eq!(original_message_count, 810);
        }
        other => panic!("expected Compaction, got {other:?}"),
    }
}
