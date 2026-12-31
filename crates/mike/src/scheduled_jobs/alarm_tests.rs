use std::os::unix::fs::PermissionsExt;

use super::super::control::{JobStatus, RunRecord, Trigger};
use super::super::jobs::PROMOTE;
use super::super::runner::{RunResult, run_job};
use super::super::view::{JobState, build_view};
use super::*;

const RULES: &str = "/home/op/mike/.claude/rules/mike-lessons.md";
const RETIRED: &str = "/home/op/radar/.claude/skills/releases/SKILL.md";
const UNWRITABLE: &str = "/mnt/gone/.claude/rules/mike-lessons.md";
const COPY: &str = "/home/op/.local/state/mike-learning-promotion/retired/ab-cd.md";
const KEPT_AT: &str = "~/.local/state/mike-learning-promotion/latest.json";

fn report_with_long_end(conflicts: &Value) -> serde_json::Result<String> {
    serde_json::to_string_pretty(&serde_json::json!({
        "conflicts": conflicts,
        "skills": (0..40).map(|n| format!("skill {n}")).collect::<Vec<_>>(),
    }))
}

fn edited_files() -> Value {
    serde_json::json!({
        RULES: format!("Generated memory/skill was edited or is not owned: {RULES}; it does not hold mike's marker, so mike left it alone"),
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

fn promote_that_prints(report: &str, code: i32) -> anyhow::Result<tempfile::TempDir> {
    let checkout = tempfile::tempdir()?;
    let script = checkout.path().join(PROMOTE.script);
    std::fs::create_dir_all(checkout.path().join("scripts"))?;
    std::fs::write(
        &script,
        format!("#!/bin/sh\ncat <<'REPORT'\n{report}\nREPORT\nexit {code}\n"),
    )?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    Ok(checkout)
}

fn replaced_file(was: &str, now: &str) -> Value {
    serde_json::json!({ "old_text": COPY, "was": was, "now": now })
}

#[tokio::test]
async fn promote_exit_four_is_an_alarm_that_names_each_replaced_file_and_its_copy()
-> anyhow::Result<()> {
    let report = serde_json::to_string_pretty(&serde_json::json!({
        "conflicts": {},
        "replaced": {
            RULES: replaced_file("changed", "written again"),
            RETIRED: replaced_file("changed", "removed"),
            UNWRITABLE: replaced_file("not recorded", "written again"),
        },
    }))?;
    let checkout = promote_that_prints(&report, 4)?;
    let run = run_job(checkout.path(), &PROMOTE, Trigger::Schedule).await;
    assert_eq!(run.result, RunResult::Alarmed(4));
    assert!(run.result.completed());
    assert_eq!(
        run.tail,
        [
            format!("changed since mike wrote it, written again: {RULES} (old text: {COPY})"),
            format!("changed since mike wrote it, removed: {RETIRED} (old text: {COPY})"),
            format!("not recorded by mike, written again: {UNWRITABLE} (old text: {COPY})"),
            format!("full report: {KEPT_AT}"),
        ]
    );
    Ok(())
}

#[test]
fn file_lines_name_refused_files_before_replaced_ones() {
    let report = serde_json::json!({
        "conflicts": { RETIRED: format!("Preserved manually edited retired file: {RETIRED}") },
        "replaced": { RULES: replaced_file("changed", "written again") },
    });
    assert_eq!(
        file_lines(&report.to_string(), KEPT_AT),
        Some(vec![
            format!("edited by hand: {RETIRED}"),
            format!("changed since mike wrote it, written again: {RULES} (old text: {COPY})"),
            format!("full report: {KEPT_AT}"),
        ])
    );
}

#[tokio::test]
async fn promote_alarm_names_the_files_in_conflict_not_the_end_of_its_report() -> anyhow::Result<()>
{
    let checkout = promote_that_prints(&report_with_long_end(&edited_files())?, 3)?;

    let run = run_job(checkout.path(), &PROMOTE, Trigger::Schedule).await;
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
fn file_lines_file_that_could_not_be_written_is_not_called_a_hand_edit() -> anyhow::Result<()> {
    let refusal = format!("Could not write {UNWRITABLE}: Permission denied (os error 13)");
    let report = report_with_long_end(&serde_json::json!({ UNWRITABLE: refusal }))?;
    assert_eq!(
        file_lines(&report, KEPT_AT),
        Some(vec![refusal, format!("full report: {KEPT_AT}")])
    );
    Ok(())
}

#[test]
fn file_lines_output_without_named_files_leaves_the_output_tail() -> anyhow::Result<()> {
    let none_named = report_with_long_end(&serde_json::json!({}))?;
    for output in [none_named.as_str(), "[1]", "conflict in memory.md", ""] {
        assert_eq!(file_lines(output, KEPT_AT), None, "{output}");
    }
    Ok(())
}
