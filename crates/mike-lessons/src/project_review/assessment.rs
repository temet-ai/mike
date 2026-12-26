use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::text::{chars, shortened};

pub const MAX_LESSONS: usize = 40;
pub const MAX_NEW: usize = 30;
pub const MAX_CHARS: usize = 8_000;
pub const MAX_FINDINGS: usize = 10;
pub const POINT_CHARS: usize = 120;
pub const DETAIL_CHARS: usize = 180;
const PROJECT_CHARS: usize = 40;
const NOTE_CHARS: usize = 80;
const TAKEN_OUT: &str = "taken out of the rules file";
const SUPPORT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Key {
    pub judged_at: DateTime<Utc>,
    pub item_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Keep,
    Watch,
    Reword,
    Join,
    Withdraw,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[i64; 5]", into = "[i64; 5]")]
pub struct Counts {
    pub judged: i64,
    pub used: i64,
    pub corrected: i64,
    pub ignored: i64,
    pub not_applicable: i64,
}

impl From<[i64; 5]> for Counts {
    fn from([judged, used, corrected, ignored, not_applicable]: [i64; 5]) -> Self {
        Self {
            judged,
            used,
            corrected,
            ignored,
            not_applicable,
        }
    }
}

impl From<Counts> for [i64; 5] {
    fn from(c: Counts) -> Self {
        [c.judged, c.used, c.corrected, c.ignored, c.not_applicable]
    }
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "judged {}, used {}, corrected {}, ignored {}, not applicable {}",
            self.judged, self.used, self.corrected, self.ignored, self.not_applicable
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonEntry {
    pub id: i64,
    #[serde(rename = "rev")]
    pub revision: i32,
    #[serde(rename = "v")]
    pub version: i32,
    #[serde(rename = "d")]
    pub decision: Decision,
    #[serde(rename = "n")]
    pub counts: Counts,
    #[serde(rename = "ev", default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<i64>,
    #[serde(rename = "to", default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<i64>,
    #[serde(rename = "with", default, skip_serializing_if = "Option::is_none")]
    pub joined_with: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prompt_only: bool,
}

impl LessonEntry {
    pub fn supported_by(mut self, evidence: &[i64]) -> Self {
        self.evidence = evidence.iter().copied().take(SUPPORT).collect();
        self
    }

    pub fn taken_out_of_rules_file(mut self) -> Self {
        self.prompt_only = true;
        self.noted(TAKEN_OUT)
    }

    pub fn noted(mut self, note: &str) -> Self {
        self.note = Some(shortened(note, NOTE_CHARS));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub id: i64,
    #[serde(rename = "v")]
    pub version: i32,
    pub point: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

impl Finding {
    pub fn new(point: &str, detail: &str) -> Self {
        Self {
            id: 0,
            version: 0,
            point: shortened(point, POINT_CHARS),
            detail: shortened(detail, DETAIL_CHARS),
            project: None,
        }
    }

    pub fn from_project(&self, project: &str) -> Self {
        Self {
            project: Some(
                self.project
                    .clone()
                    .unwrap_or_else(|| shortened(project, PROJECT_CHARS)),
            ),
            ..self.clone()
        }
    }

    pub fn first_recorded_in(&self, version: i32) -> bool {
        self.version == version && self.project.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    #[serde(rename = "p")]
    pub path: String,
    #[serde(rename = "h")]
    pub hash: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assessment {
    #[serde(skip)]
    pub version: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Key>,
    pub request_sha: String,
    #[serde(default)]
    pub lessons: Vec<LessonEntry>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub files: Vec<FileRef>,
    #[serde(default)]
    pub questions: Vec<i64>,
    #[serde(default)]
    pub open_questions: i64,
    #[serde(default)]
    pub last_finding: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Change {
    pub position: Option<Key>,
    pub request_sha: String,
    pub lessons: Vec<LessonEntry>,
    pub standing: Vec<i64>,
    pub findings: Vec<Finding>,
    pub files: Vec<FileRef>,
    pub questions: Vec<i64>,
    pub open_questions: i64,
}

impl Assessment {
    pub fn next(&self, change: Change) -> Self {
        let version = self.version + 1;
        let mut lessons = change.lessons;
        for entry in &mut lessons {
            entry.version = version;
        }
        for earlier in &self.lessons {
            if !lessons.iter().any(|entry| entry.id == earlier.id) {
                lessons.push(earlier.clone());
            }
        }
        lessons.sort_by_key(|entry| std::cmp::Reverse(entry.version));
        lessons.truncate(MAX_LESSONS);
        let (findings, last_finding) =
            self.findings_after(version, &change.standing, change.findings);
        let mut next = Self {
            version,
            position: change.position.max(self.position),
            request_sha: change.request_sha,
            lessons,
            findings,
            files: change.files,
            questions: change.questions,
            open_questions: change.open_questions,
            last_finding,
        };
        next.fit();
        next
    }

    fn findings_after(
        &self,
        version: i32,
        standing: &[i64],
        new: Vec<Finding>,
    ) -> (Vec<Finding>, i64) {
        let mut findings: Vec<Finding> = self
            .findings
            .iter()
            .filter(|finding| standing.contains(&finding.id))
            .cloned()
            .collect();
        let mut last = self.last_finding;
        for mut finding in new.into_iter().take(MAX_FINDINGS) {
            last += 1;
            finding.id = last;
            finding.version = version;
            findings.push(finding);
        }
        let oldest = findings.len().saturating_sub(MAX_FINDINGS);
        findings.drain(..oldest);
        (findings, last)
    }

    fn fit(&mut self) {
        while self.chars() > MAX_CHARS {
            if self
                .lessons
                .last()
                .is_some_and(|entry| entry.version < self.version)
            {
                self.lessons.pop();
            } else if self.files.pop().is_none() && self.lessons.pop().is_none() {
                return;
            }
        }
    }

    pub fn chars(&self) -> usize {
        serde_json::to_string(self).map_or(usize::MAX, |json| chars(&json))
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for entry in &self.lessons {
            out.push_str(&entry_line(entry));
        }
        for finding in &self.findings {
            out.push_str(&finding_line(finding));
        }
        out.truncate(
            out.char_indices()
                .nth(MAX_CHARS)
                .map_or(out.len(), |(at, _)| at),
        );
        out
    }
}

fn entry_line(entry: &LessonEntry) -> String {
    let decided = match (entry.decision, entry.replacement) {
        (Decision::Keep, _) => "kept".to_owned(),
        (Decision::Watch, _) => "watched".to_owned(),
        (Decision::Reword, Some(to)) => entry.joined_with.map_or_else(
            || format!("reworded as {to}"),
            |other| format!("joined with L{other} as {to}"),
        ),
        (Decision::Reword, None) => "reworded".to_owned(),
        (Decision::Join, _) => "joined".to_owned(),
        (Decision::Withdraw, _) => "withdrawn".to_owned(),
    };
    let [judged, used, corrected, ignored, other] = entry.counts.into();
    let note = entry
        .note
        .as_ref()
        .map_or_else(String::new, |note| format!(" ({note})"));
    format!(
        "L{} r{} {decided} in v{}: {judged}/{used}/{corrected}/{ignored}/{other}{note}\n",
        entry.id, entry.revision, entry.version
    )
}

fn finding_line(finding: &Finding) -> String {
    let from = finding
        .project
        .as_ref()
        .map_or_else(String::new, |project| format!(", from {project}"));
    format!(
        "F{} (v{}{from}): {} - {}\n",
        finding.id, finding.version, finding.point, finding.detail
    )
}

#[cfg(test)]
#[path = "assessment_tests.rs"]
mod tests;
