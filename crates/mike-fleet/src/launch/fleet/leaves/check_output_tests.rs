use serde_json::{Value, json};

use super::{NoOutput, RunOutput, output_of, without_output};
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

#[tokio::test]
async fn a_command_without_output_is_named_by_what_became_of_its_newest_run() {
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
            Some(NoOutput::StillRunning),
        ),
    ] {
        let output = output_of(&ran(Some(content.clone()))).await;
        assert_eq!(without_output(Some(&output)), expected, "{content}");
    }
}

#[tokio::test]
async fn a_run_whose_result_is_still_being_stored_is_not_called_missing() {
    let output = output_of(&ran(None)).await;
    assert_eq!(without_output(Some(&output)), None);
}

#[tokio::test]
async fn only_the_commands_own_output_file_is_read() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let lost = RunOutput::Lost { failed: false };
    for (name, expected) in [
        ("b1.output", RunOutput::Printed("12 passed".to_owned())),
        ("b2.output", lost.clone()),
        ("notes.txt", lost),
    ] {
        let path = folder.path().join(name);
        std::fs::write(&path, "12 passed\n")?;
        let reply = format!(
            "Command running in background with ID: b1. Output is being written to: {}. You will be notified.",
            path.display()
        );
        let mut row = ran(Some(json!(reply)));
        row.finished_at = Some(chrono::Utc::now());
        assert_eq!(output_of(&row).await, expected, "{name}");
    }
    Ok(())
}
