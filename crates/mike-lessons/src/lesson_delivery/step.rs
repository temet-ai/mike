use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::lesson_cache::InjectableLesson;

const BOUNDARY: &str = "post_tool_batch";
const TOOLS: [&str; 8] = [
    "Read",
    "Grep",
    "Glob",
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "Bash",
];
const STAGES: [&str; 8] = [
    "read", "write", "edit", "check", "review", "commit", "push", "build",
];
const CHECKS: [&str; 6] = [
    "cargo test",
    "cargo check",
    "cargo clippy",
    "cargo nextest run",
    "pytest",
    "test",
];
const ADVICE: [&str; 4] = ["correction", "convention", "warning", "preference"];
const MOST_OF_EACH: usize = 8;
const FILES_NAMED: usize = 3;
const LONGEST_PATH: usize = 256;
const LONGEST_ADVICE: usize = 1_600;
const LONGEST_ID: usize = 128;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ToolContext {
    pub boundary: String,
    pub tools: Vec<String>,
    pub paths: Vec<String>,
    pub stages: Vec<String>,
    pub failed: Vec<String>,
    pub check: Vec<String>,
    pub tool_use: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Step {
    pub did: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<&'static str>,
}

fn known(vocabulary: &[&'static str], said: &[String]) -> Vec<&'static str> {
    let mut found = Vec::new();
    for word in said.iter().take(MOST_OF_EACH) {
        let word = vocabulary.iter().find(|known| *known == word);
        if let Some(word) = word.filter(|word| !found.contains(*word)) {
            found.push(*word);
        }
    }
    found
}

fn is_a_plain_path(path: &str) -> bool {
    (1..=LONGEST_PATH).contains(&path.len())
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./".contains(&byte))
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn files(said: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for path in said.iter().take(MOST_OF_EACH) {
        if is_a_plain_path(path) && !found.contains(path) {
            found.push(path.clone());
        }
    }
    found
}

impl ToolContext {
    pub fn last_call(&self) -> Option<&str> {
        self.tool_use.as_deref().filter(|id| {
            (1..=LONGEST_ID).contains(&id.len())
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        })
    }

    pub fn step(&self) -> Option<Step> {
        if self.boundary != BOUNDARY || known(&TOOLS, &self.tools).is_empty() {
            return None;
        }
        let step = Step {
            did: known(&STAGES, &self.stages),
            files: files(&self.paths),
            checks: known(&CHECKS, &self.check),
            failed: known(&TOOLS, &self.failed),
        };
        (step != Step::default()).then_some(step)
    }
}

impl Step {
    fn is(&self, stage: &str) -> bool {
        self.did.contains(&stage)
    }

    fn worked_on(&self) -> Option<String> {
        let verb = [
            ("edit", "Editing"),
            ("write", "Writing"),
            ("read", "Reading"),
        ]
        .into_iter()
        .find_map(|(stage, verb)| self.is(stage).then_some(verb))
        .unwrap_or("Working on");
        let named: Vec<&str> = self
            .files
            .iter()
            .take(FILES_NAMED)
            .map(String::as_str)
            .collect();
        (!named.is_empty()).then(|| format!("{verb} {}", named.join(", ")))
    }

    pub fn words(&self) -> String {
        let ran = (!self.checks.is_empty()).then(|| format!("running {}", self.checks.join(", ")));
        let stages = [
            ("build", "building"),
            ("commit", "committing with git"),
            ("push", "pushing with git"),
            ("review", "reviewing the changes with git"),
        ];
        let stages = stages
            .into_iter()
            .filter(|(stage, _)| self.is(stage))
            .map(|(_, words)| words.to_owned());
        let failed = self
            .failed
            .contains(&"Bash")
            .then(|| "a command failed".to_owned());
        let said: Vec<String> = self
            .worked_on()
            .into_iter()
            .chain(ran)
            .chain(stages)
            .chain(failed)
            .collect();
        said.join("; ")
    }

    pub fn flat(&self, matched: f32) -> Value {
        let yes = |is: bool| json!(u8::from(is));
        let mut numbers: Map<String, Value> = STAGES
            .iter()
            .map(|stage| (format!("did_{stage}"), yes(self.is(stage))))
            .collect();
        numbers.insert("step_match".to_owned(), json!(matched));
        numbers.insert("files".to_owned(), json!(self.files.len()));
        numbers.insert("ran_a_check".to_owned(), yes(!self.checks.is_empty()));
        numbers.insert("failed".to_owned(), yes(!self.failed.is_empty()));
        Value::Object(numbers)
    }
}

pub fn is_advice(lesson: &InjectableLesson) -> bool {
    let text = lesson.text.trim();
    ADVICE.contains(&lesson.kind.as_str())
        && !text.is_empty()
        && text.len() <= LONGEST_ADVICE
        && !text.contains(['<', '>'])
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
