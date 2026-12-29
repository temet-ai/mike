use std::collections::VecDeque;

use serde_json::Value;

const EDITED: [&str; 2] = [
    "Generated memory/skill was edited or is not owned",
    "Preserved manually edited retired file",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AlarmText {
    OutputTail,
    FilesInReport { kept_at: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Alarm {
    pub(super) exits: &'static [i32],
    pub(super) text: AlarmText,
}

impl Alarm {
    pub(super) fn covers(self, code: i32) -> bool {
        self.exits.contains(&code)
    }

    pub(super) fn stdout_lines_needed(self) -> Option<usize> {
        match self.text {
            AlarmText::OutputTail => None,
            AlarmText::FilesInReport { .. } => Some(usize::MAX),
        }
    }

    pub(super) fn lines(self, stdout: &VecDeque<String>) -> Option<Vec<String>> {
        match self.text {
            AlarmText::OutputTail => None,
            AlarmText::FilesInReport { kept_at } => {
                let report: Vec<&str> = stdout.iter().map(String::as_str).collect();
                file_lines(&report.join("\n"), kept_at)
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

fn replaced_line(path: &str, file: &Value) -> String {
    let field = |name| file.get(name).and_then(Value::as_str).unwrap_or_default();
    let was = match field("was") {
        "not recorded" => "not recorded by mike",
        _ => "changed since mike wrote it",
    };
    format!(
        "{was}, {}: {path} (old text: {})",
        field("now"),
        field("old_text")
    )
}

fn file_lines(report: &str, kept_at: &str) -> Option<Vec<String>> {
    let report: Value = serde_json::from_str(report).ok()?;
    let files = |key| {
        report
            .get(key)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
    };
    let refused =
        files("conflicts").map(|(path, why)| conflict_line(path, why.as_str().unwrap_or(path)));
    let replaced = files("replaced").map(|(path, file)| replaced_line(path, file));
    let mut lines: Vec<String> = refused.chain(replaced).collect();
    if lines.is_empty() {
        return None;
    }
    lines.push(format!("full report: {kept_at}"));
    Some(lines)
}

#[cfg(test)]
#[path = "alarm_tests.rs"]
mod tests;
