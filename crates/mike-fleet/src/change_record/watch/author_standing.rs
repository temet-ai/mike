use chrono::{DateTime, Duration, Utc};

use super::author::{LATE_ROW_MS, blob_text, ran_at, written_texts};
use super::author_text::added_lines;
use super::author_trace::writes_every_line;
use super::author_whole::{Wrote, exact_writer};
use super::git::Git;
use super::naming::{Around, Look};
use super::record::{Burst, Changed};
use crate::change_record::ShellRun;
use crate::llm::decisions::learning::ExampleKey;
use crate::store::persistence::change_record::EditCall;
use crate::store::persistence::change_record::asked_changes::KeptLabel;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

fn cited_by(label: &KeptLabel) -> Option<Wrote> {
    Some(Wrote {
        session: label.session_id?,
        tool_use_id: label.source_key.strip_prefix("tool_use:")?.parse().ok()?,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    pub author: Option<i64>,
    pub texts: Option<(Option<&'a str>, &'a str)>,
    pub runs: &'a [ShellRun],
    pub calls: &'a [EditCall],
    pub file: &'a str,
    pub at: DateTime<Utc>,
}

fn is_in(call: &EditCall, after: &str) -> Option<bool> {
    Some(written_texts(call)?.iter().all(|text| after.contains(text)))
}

impl Seen<'_> {
    fn command_is_refuted(
        &self,
        cited: Wrote,
        command: &str,
        (before, after): (Option<&str>, &str),
    ) -> bool {
        let lines = added_lines(before, after);
        let others = self
            .runs
            .iter()
            .filter(|run| run.session_id != cited.session);
        let is_shared = others
            .filter_map(|run| run.command.as_deref())
            .any(|other| lines.iter().any(|line| other.contains(line)));
        is_shared || !writes_every_line(command, self.file, before, after)
    }

    fn edit_is_refuted(&self, cited: Wrote, call: &EditCall, after: &str) -> bool {
        let is_shared = self
            .calls
            .iter()
            .filter(|other| other.session_id != cited.session && ran_at(other, self.at))
            .any(|other| is_in(other, after) == Some(true));
        is_shared || is_in(call, after) == Some(false)
    }

    pub fn refutes(&self, cited: Wrote) -> bool {
        if let Some(author) = self.author {
            return author != cited.session;
        }
        let Some(texts) = self.texts else {
            return false;
        };
        let run = self
            .runs
            .iter()
            .find(|run| run.tool_use_id == cited.tool_use_id);
        if let Some(command) = run.and_then(|run| run.command.as_deref()) {
            return self.command_is_refuted(cited, command, texts);
        }
        self.calls
            .iter()
            .find(|call| call.tool_use_id == cited.tool_use_id)
            .is_some_and(|call| self.edit_is_refuted(cited, call, texts.1))
    }
}

pub struct SecondLook<'a> {
    pub wrote: Option<Wrote>,
    before: Option<String>,
    after: Option<String>,
    is_readable: bool,
    runs: &'a [ShellRun],
    calls: Vec<EditCall>,
    file: String,
    at: DateTime<Utc>,
}

impl<'a> SecondLook<'a> {
    pub async fn of(
        persist: &PersistHandle,
        git: &Git,
        (burst, around, look): (&Burst, &'a Around, &Look),
    ) -> Result<Option<Self>, PersistError> {
        let change = burst.changes.first().map(|unnamed| &unnamed.change);
        let Some(Changed::File {
            path,
            before_sha,
            after_sha,
        }) = change
        else {
            return Ok(None);
        };
        let file = git.absolute(path).to_string_lossy().into_owned();
        let edits = burst.windows.edits();
        let until = edits.to + Duration::milliseconds(LATE_ROW_MS);
        let calls = persist
            .fleet()
            .tool_calls_naming_path(&file, edits.from, until)
            .await?;
        let before = blob_text(git, before_sha.as_deref()).await;
        let mut seen = Self {
            wrote: None,
            is_readable: before.is_some() || before_sha.is_none(),
            before,
            after: blob_text(git, after_sha.as_deref()).await,
            runs: &around.shells,
            calls,
            file,
            at: edits.to,
        };
        seen.wrote = exact_writer(persist, &look.who, &seen.calls, seen.texts()).await?;
        Ok(Some(seen))
    }

    fn texts(&self) -> Option<(Option<&str>, &str)> {
        let after = self.after.as_deref().filter(|_| self.is_readable)?;
        Some((self.before.as_deref(), after))
    }

    pub async fn refuted<'k>(
        &self,
        persist: &PersistHandle,
        kept: impl Iterator<Item = &'k KeptLabel>,
    ) -> Result<Vec<ExampleKey>, PersistError> {
        let seen = Seen {
            author: self.wrote.map(|wrote| wrote.session),
            texts: self.texts(),
            runs: self.runs,
            calls: &self.calls,
            file: &self.file,
            at: self.at,
        };
        let mut gone = Vec::new();
        for label in kept {
            let Some(cited) = cited_by(label) else {
                continue;
            };
            if seen.refutes(cited) || persist.fleet().ended_badly(cited.tool_use_id).await? {
                gone.push(label.key());
            }
        }
        Ok(gone)
    }
}

#[cfg(test)]
#[path = "author_standing_tests.rs"]
mod tests;
