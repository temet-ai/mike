use super::runtime_rows_possible;
use crate::store::persistence::runtime::SessionObservationRow;

fn observed(runtime: &str) -> SessionObservationRow {
    SessionObservationRow {
        session_uuid: uuid::Uuid::new_v4(),
        runtime: runtime.into(),
        source: "wire".into(),
        source_version: None,
        fidelity: "wire".into(),
        completeness: "captured".into(),
        observed_at: None,
        lifecycle: None,
        lifecycle_at: None,
        control: None,
        requested_model: None,
        observed_model: None,
        usage_scope: None,
        usage_basis: None,
        input_tokens: None,
        cached_input_tokens: None,
        output_tokens: None,
        reasoning_output_tokens: None,
        total_tokens: None,
        context_window: None,
        model_call_count: 0,
    }
}

#[test]
fn runtime_rows_possible_claude_session_skips_capture_and_item_reads() {
    assert!(!runtime_rows_possible(Some(&observed("claude"))));
}

#[test]
fn runtime_rows_possible_unknown_session_skips_capture_and_item_reads() {
    assert!(!runtime_rows_possible(None));
}

#[test]
fn runtime_rows_possible_codex_session_reads_captures_and_items() {
    assert!(runtime_rows_possible(Some(&observed("codex"))));
}
