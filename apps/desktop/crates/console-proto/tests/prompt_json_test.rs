use console_proto::Prompt;
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../..")
            .join("proto/testdata/prompts")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("read {name}: {e}"))
}

#[test]
fn decodes_golden_prompt_list() {
    let prompts: Vec<Prompt> =
        serde_json::from_str(fixture("list.json").trim()).expect("decode prompts fixture");

    assert_eq!(prompts.len(), 3);
    assert_eq!(prompts[0].id, "prompt_1");
    assert_eq!(prompts[0].name, "Release notes");
    assert!(prompts[0].enabled);
    assert_eq!(prompts[0].created_at, 1_700_000_000_000);

    // A disabled prompt omits `enabled` on the wire and decodes to false.
    assert_eq!(prompts[1].id, "prompt_2");
    assert_eq!(prompts[1].name, "Push branch");
    assert!(!prompts[1].enabled);
    assert_eq!(prompts[1].updated_at, 1_700_000_000_003);

    assert_eq!(prompts[2].id, "prompt_3");
    assert_eq!(prompts[2].project_id, "project_1");
    assert!(prompts[2].enabled);
}

#[test]
fn ignores_unknown_prompt_fields() {
    let prompt: Prompt = serde_json::from_str(
        r#"{"id":"p","name":"n","content":"c","enabled":true,"futureField":"x"}"#,
    )
    .expect("unknown fields must be ignored");
    assert_eq!(prompt.name, "n");
    assert!(prompt.enabled);
}
