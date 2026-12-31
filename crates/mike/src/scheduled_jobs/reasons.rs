use super::runner::SCHEMA_MISMATCH;
use crate::mike_state::failing::{Reason, report_path};
use crate::store::persistence::scheduled_job_runs::JobRunRow;

const PRINTED_NOTHING: &str = "the run printed nothing";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ended {
    Well,
    Failed(Vec<Reason>),
    NotCounted,
}

pub(crate) fn how_it_ended(run: &JobRunRow) -> Ended {
    let detail = run.result_detail.as_deref().unwrap_or_default();
    let code = run.exit_code.unwrap_or_default();
    match run.result_kind.as_str() {
        "succeeded" => Ended::Well,
        "alarmed" => Ended::Failed(ended_with(
            &format!("an alarm (exit code {code})"),
            alarm_lines(&run.output_tail),
        )),
        "exited" => Ended::Failed(ended_with(
            &format!("exit code {code}"),
            failure_lines(&run.output_tail),
        )),
        "timed_out" => one("it ran past its time limit and was stopped"),
        "signalled" => one("it was ended by a signal"),
        _ if detail.contains(SCHEMA_MISMATCH) => Ended::NotCounted,
        _ => one(&format!("it could not be run: {detail}")),
    }
}

fn one(text: &str) -> Ended {
    Ended::Failed(vec![Reason::new("", text)])
}

fn ended_with(ended: &str, lines: Vec<&str>) -> Vec<Reason> {
    if lines.is_empty() {
        return vec![Reason::new(ended, PRINTED_NOTHING)];
    }
    lines
        .into_iter()
        .map(|line| Reason::new(ended, line))
        .collect()
}

fn printed(output: &str) -> impl DoubleEndedIterator<Item = &str> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && report_path(line).is_none())
}

fn alarm_lines(output: &str) -> Vec<&str> {
    printed(output).collect()
}

fn failure_lines(output: &str) -> Vec<&str> {
    let marked: Vec<&str> = printed(output)
        .filter(|line| line.contains("FAILED "))
        .collect();
    if !marked.is_empty() {
        return marked;
    }
    printed(output)
        .rfind(|line| line.starts_with("Error:"))
        .or_else(|| printed(output).next_back())
        .into_iter()
        .collect()
}

#[cfg(test)]
#[path = "reasons_tests.rs"]
mod tests;
