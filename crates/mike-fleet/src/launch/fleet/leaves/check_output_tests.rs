use serde_json::{Value, json};

use super::{NoOutput, without_output};
use crate::store::persistence::fleet::TreeResultRow;

fn ran(content: Option<Value>) -> TreeResultRow {
    TreeResultRow {
        use_id: 1,
        seat: Some("rust-P1".into()),
        session_uuid: None,
        command: Some("make test".into()),
        started_at: None,
        finished_at: None,
        is_error: Some(false),
        content,
    }
}

#[test]
fn a_command_without_output_is_named_by_what_became_of_its_newest_run() {
    assert_eq!(without_output(None), Some(NoOutput::NeverRun));
    for (content, expected) in [
        (json!("12 passed"), None),
        (json!([{"type": "text", "text": "12 passed"}]), None),
        (json!(" \n"), Some(NoOutput::PrintedNothing)),
        (
            json!("(Bash completed with no output)"),
            Some(NoOutput::PrintedNothing),
        ),
        (
            json!("Command running in background with ID: b1. Output is being written to: /tmp/b1"),
            Some(NoOutput::Background),
        ),
    ] {
        assert_eq!(
            without_output(Some(&ran(Some(content.clone())))),
            expected,
            "{content}"
        );
    }
}

#[test]
fn a_run_whose_result_is_still_being_stored_is_not_called_missing() {
    assert_eq!(without_output(Some(&ran(None))), None);
}
