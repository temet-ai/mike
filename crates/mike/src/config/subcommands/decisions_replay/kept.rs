use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};

use crate::llm::decisions::DecisionRequest;
use crate::llm::decisions::learning::text::digest_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::config::subcommands) enum Keeps {
    Digest,
    Text,
}

impl Keeps {
    pub(super) fn request(self, request: &DecisionRequest) -> Value {
        let digest = digest_of(&request.state, &request.questions);
        let questions = json!(request.questions);
        match self {
            Self::Digest => json!({
                "model": request.model,
                "digest": digest,
                "questions": types_of(&questions),
            }),
            Self::Text => json!({
                "model": request.model,
                "digest": digest,
                "questions": questions,
                "state": request.state,
            }),
        }
    }
}

pub(in crate::config::subcommands) fn types_of(questions: &Value) -> Value {
    let types: Map<String, Value> = questions
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, question)| (key.clone(), json!({ "type": question["type"] })))
        .collect();
    Value::Object(types)
}

#[derive(Debug, Clone)]
pub(in crate::config::subcommands) struct Output {
    path: PathBuf,
    folder: PathBuf,
    pub keeps: Keeps,
}

impl Output {
    pub(in crate::config::subcommands) fn at(path: &Path, with_text: bool) -> Result<Self> {
        let folder = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .with_context(|| format!("the folder of {}", path.display()))?;
        anyhow::ensure!(
            !with_text || !is_in_a_repository(&folder),
            "--with-text writes what sessions said, and {} is inside a git repository. Choose a folder outside of one.",
            folder.display()
        );
        Ok(Self {
            path: path.to_owned(),
            folder,
            keeps: if with_text {
                Keeps::Text
            } else {
                Keeps::Digest
            },
        })
    }

    pub(in crate::config::subcommands) fn write<'a>(
        &self,
        lines: impl IntoIterator<Item = &'a Value>,
    ) -> Result<()> {
        use std::io::Write as _;
        let creating = || format!("creating {}", self.path.display());
        let mut file = tempfile::NamedTempFile::new_in(&self.folder).with_context(creating)?;
        for line in lines {
            writeln!(file, "{line}")?;
        }
        file.persist(&self.path)
            .map_err(|refused| refused.error)
            .with_context(creating)?;
        if self.keeps == Keeps::Text {
            eprintln!(
                "{} holds what sessions said. mike cannot erase it when a session is left out later: delete it once you have used it.",
                self.path.display()
            );
        }
        Ok(())
    }
}

fn is_in_a_repository(folder: &Path) -> bool {
    folder
        .ancestors()
        .any(|folder| folder.join(".git").exists())
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
