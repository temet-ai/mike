use std::os::unix::fs::PermissionsExt;

use super::super::control::{JobStatus, RunRecord, Trigger};
use super::super::jobs::PROMOTE;
use super::super::runner::{RunResult, run_job};
use super::super::view::{JobState, build_view};
use super::*;

const RULES: &str = "/home/op/mike/.claude/rules/mike-lessons.md";
const RETIRED: &str = "/home/op/radar/.claude/skills/releases/SKILL.md";
const UNWRITABLE: &str = "/mnt/gone/.claude/rules/mike-lessons.md";
const KEPT_AT: &str = "~/.local/state/mike-learning-promotion/latest.json";

fn report_with_long_end(conflicts: &Value) -> serde_json::Result<String> {
    serde_json::to_string_pretty(&serde_json::json!({
        "conflicts": conflicts,
        "skills": (0..40).map(|n| format!("skill {n}")).collect::<Vec<_>>(),
    }))
}

fn edited_files() -> Value {
    serde_json::json!({
        RULES: format!("Generated memory/skill was edited or is not owned: {RULES}; preserve and reconcile it"),
        RETIRED: format!("Preserved manually edited retired file: {RETIRED}"),
    })
}

fn named(files: &[&str]) -> Vec<String> {
    files
        .iter()
        .map(|file| format!("edited by hand: {file}"))
        .chain(std::iter::once(format!("full report: {KEPT_AT}")))
        .collect()
}

#[tokio::test]
async fn promote_alarm_names_the_files_in_conflict_not_the_end_of_its_report() -> anyhow::Result<()>
{
    let checkout = tempfile::tempdir()?;
    let script = checkout.path().join(PROMOTE.script);
    std::fs::create_dir_all(checkout.path().join("scripts"))?;
    let report = report_with_long_end(&edited_files())?;
    std::fs::write(
        &script,
        format!("#!/bin/sh\ncat <<'REPORT'\n{report}\nREPORT\nexit 3\n"),
    )?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;

    let run = run_job(checkout.path(), &PROMOTE).await;
    assert_eq!(run.result, RunResult::Alarmed(3));
    assert_eq!(run.tail, named(&[RULES, RETIRED]));

    let now = chrono::Utc::now();
    let status = JobStatus {
        started: true,
        enabled: true,
        root: Some(checkout.path().to_owned()),
        last_started_at: Some(now),
        last_run: Some(RunRecord {
            trigger: Trigger::Schedule,
            started_at: now,
            finished_at: now,
            duration_ms: 1,
            result: run.result,
            tail: run.tail,
        }),
        ..JobStatus::default()
    };
    let view = build_view(&PROMOTE, &status, None, now);
    assert_eq!(view.state, JobState::Ok);
    assert!(
        view.detail
            .contains(&format!("Alarm output: edited by hand: {RULES}; ")),
        "{}",
        view.detail
    );
    Ok(())
}

#[test]
fn conflict_lines_file_that_could_not_be_written_is_not_called_a_hand_edit() -> anyhow::Result<()> {
    let refusal = format!("Could not write {UNWRITABLE}: Permission denied (os error 13)");
    let report = report_with_long_end(&serde_json::json!({ UNWRITABLE: refusal }))?;
    assert_eq!(
        conflict_lines(&report, KEPT_AT),
        Some(vec![refusal, format!("full report: {KEPT_AT}")])
    );
    Ok(())
}

#[test]
fn conflict_lines_output_without_named_conflicts_leaves_the_output_tail() -> anyhow::Result<()> {
    let none_named = report_with_long_end(&serde_json::json!({}))?;
    for output in [none_named.as_str(), "[1]", "conflict in memory.md", ""] {
        assert_eq!(conflict_lines(output, KEPT_AT), None, "{output}");
    }
    Ok(())
}
