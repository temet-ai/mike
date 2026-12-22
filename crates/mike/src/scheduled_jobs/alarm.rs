use std::collections::VecDeque;

use serde_json::Value;

const EDITED: [&str; 2] = [
    "Generated memory/skill was edited or is not owned",
    "Preserved manually edited retired file",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AlarmText {
    OutputTail,
    ConflictsInReport { kept_at: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Alarm {
    pub(super) exit: i32,
    pub(super) text: AlarmText,
}

impl Alarm {
    pub(super) fn stdout_lines_needed(self) -> Option<usize> {
        match self.text {
            AlarmText::OutputTail => None,
            AlarmText::ConflictsInReport { .. } => Some(usize::MAX),
        }
    }

    pub(super) fn lines(self, stdout: &VecDeque<String>) -> Option<Vec<String>> {
        match self.text {
            AlarmText::OutputTail => None,
            AlarmText::ConflictsInReport { kept_at } => {
                let report: Vec<&str> = stdout.iter().map(String::as_str).collect();
                conflict_lines(&report.join("\n"), kept_at)
            }
        }
    }
}

fn conflict_line(path: &str, message: &str) -> String {
    if EDITED.iter().any(|edited| message.starts_with(edited)) {
        format!("edited by hand: {path}")
    } else {
        message.to_owned()
    }
}

fn conflict_lines(report: &str, kept_at: &str) -> Option<Vec<String>> {
    let report: Value = serde_json::from_str(report).ok()?;
    let conflicts = report.get("conflicts")?.as_object()?;
    if conflicts.is_empty() {
        return None;
    }
    let lines = conflicts
        .iter()
        .map(|(path, message)| conflict_line(path, message.as_str().unwrap_or(path)))
        .chain(std::iter::once(format!("full report: {kept_at}")));
    Some(lines.collect())
}

#[cfg(test)]
#[path = "alarm_tests.rs"]
mod tests;
