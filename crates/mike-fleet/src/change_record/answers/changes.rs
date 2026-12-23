use crate::store::persistence::fleet_repo::FleetPersist as _;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::HashSet;

use super::caller::{AnswerError, Caller};
use super::lines::{ChangeLine, line_of, names_for};
use crate::change_record::{ChangeKind, ChangeQuery};
use crate::store::persistence::PersistHandle;

const DEFAULT_LIMIT: i64 = 200;
const FIRST_LOOK_HOURS: i64 = 6;
const HISTORY_READ: i64 = 500;
const OWN_KINDS: [ChangeKind; 3] = [
    ChangeKind::Edit,
    ChangeKind::ShellChange,
    ChangeKind::Commit,
];
const READ_WINDOW_DAYS: i64 = 7;
const MAX_PREFIXES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Since {
    Place,
    Time(DateTime<Utc>),
    Commit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Mine,
    All,
    Paths(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangesAnswer {
    pub lines: Vec<ChangeLine>,
    pub more: bool,
    pub place: i64,
}

impl ChangesAnswer {
    fn empty(place: i64) -> Self {
        Self {
            lines: Vec::new(),
            more: false,
            place,
        }
    }
}

pub async fn changes(
    persist: &PersistHandle,
    caller: &Caller,
    since: &Since,
    scope: &Scope,
) -> Result<ChangesAnswer, AnswerError> {
    changes_limited(persist, caller, since, scope, DEFAULT_LIMIT).await
}

pub async fn changes_limited(
    persist: &PersistHandle,
    caller: &Caller,
    since: &Since,
    scope: &Scope,
    limit: i64,
) -> Result<ChangesAnswer, AnswerError> {
    let place = persist
        .fleet()
        .change_place(caller.session_id, &caller.checkout)
        .await?;
    changes_from_place(persist, caller, since, scope, limit, place).await
}

pub(super) async fn changes_from_place(
    persist: &PersistHandle,
    caller: &Caller,
    since: &Since,
    scope: &Scope,
    limit: i64,
    place: i64,
) -> Result<ChangesAnswer, AnswerError> {
    let Some(prefixes) = prefixes_for(persist, caller, scope).await? else {
        return Ok(ChangesAnswer::empty(place));
    };
    let Some(after_id) = start_after(persist, caller, since, place).await? else {
        return Ok(ChangesAnswer::empty(place));
    };
    let query = ChangeQuery {
        checkout: caller.checkout.clone(),
        after_id,
        path_prefixes: prefixes,
        exclude_session: Some(caller.session_id),
        kinds: Vec::new(),
        limit: limit + 1,
    };
    let mut rows = persist.fleet().change_events_after(&query).await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let names = names_for(persist, &rows).await?;
    let lines: Vec<ChangeLine> = rows.iter().map(|e| line_of(e, &names)).collect();
    let moved_to = rows.last().map_or(place, |last| last.id.max(place));
    if moved_to > place {
        persist
            .fleet()
            .move_change_place(caller.session_id, &caller.checkout, moved_to)
            .await?;
    }
    Ok(ChangesAnswer {
        lines,
        more,
        place: moved_to,
    })
}

async fn start_after(
    persist: &PersistHandle,
    caller: &Caller,
    since: &Since,
    place: i64,
) -> Result<Option<i64>, AnswerError> {
    match since {
        Since::Place if place > 0 => Ok(Some(place)),
        Since::Place => {
            let from = Utc::now() - Duration::hours(FIRST_LOOK_HOURS);
            id_before_time(persist, caller, from).await
        }
        Since::Time(from) => id_before_time(persist, caller, *from).await,
        Since::Commit(sha) => {
            let commits = persist
                .fleet()
                .latest_change_events(&caller.checkout, &[], &[ChangeKind::Commit], HISTORY_READ)
                .await?;
            commits
                .iter()
                .find(|e| e.after_sha.as_deref().is_some_and(|s| s.starts_with(sha)))
                .map(|e| Some(e.id))
                .ok_or_else(|| AnswerError::UnknownCommit(sha.clone()))
        }
    }
}

async fn id_before_time(
    persist: &PersistHandle,
    caller: &Caller,
    from: DateTime<Utc>,
) -> Result<Option<i64>, AnswerError> {
    let recent = persist
        .fleet()
        .latest_change_events(&caller.checkout, &[], &[], HISTORY_READ)
        .await?;
    Ok(recent
        .iter()
        .filter(|e| e.at >= from)
        .map(|e| e.id)
        .min()
        .map(|first| first - 1))
}

async fn prefixes_for(
    persist: &PersistHandle,
    caller: &Caller,
    scope: &Scope,
) -> Result<Option<Vec<String>>, AnswerError> {
    match scope {
        Scope::All => Ok(Some(Vec::new())),
        Scope::Paths(paths) => Ok((!paths.is_empty()).then(|| paths.clone())),
        Scope::Mine => {
            let own = own_paths(persist, caller).await?;
            let seen = read_paths(persist, caller).await?;
            let paths = watched_paths(&caller.task_files, &own, &seen);
            Ok((!paths.is_empty()).then_some(paths))
        }
    }
}

fn watched_paths(task_files: &[String], own: &[String], seen: &[String]) -> Vec<String> {
    let in_turn = (0..own.len().max(seen.len()))
        .flat_map(|n| [own.get(n), seen.get(n)])
        .flatten();
    let mut taken = HashSet::new();
    task_files
        .iter()
        .chain(in_turn)
        .filter(|path| taken.insert(path.as_str()))
        .take(MAX_PREFIXES)
        .cloned()
        .collect()
}

async fn own_paths(persist: &PersistHandle, caller: &Caller) -> Result<Vec<String>, AnswerError> {
    let own = persist
        .fleet()
        .latest_change_events_by(
            caller.session_id,
            &caller.checkout,
            &OWN_KINDS,
            HISTORY_READ,
        )
        .await?;
    Ok(own.into_iter().flat_map(|e| e.paths).collect())
}

async fn read_paths(persist: &PersistHandle, caller: &Caller) -> Result<Vec<String>, AnswerError> {
    let since = Utc::now() - Duration::days(READ_WINDOW_DAYS);
    let seen = persist
        .fleet()
        .paths_seen_by(caller.session_id, since)
        .await?;
    let root = format!("{}/", caller.checkout.trim_end_matches('/'));
    Ok(seen
        .into_iter()
        .filter_map(|s| s.path.strip_prefix(&root).map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watched_paths_after_one_command_changed_600_files_keep_the_task_and_what_was_seen() {
        let named = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let own: Vec<String> = (0..600).map(|n| format!("gen/{n}.rs")).collect();
        let seen = named(&["src/read.rs", "gen/0.rs", "src/mine.rs"]);
        let watched = watched_paths(&named(&["src/task.rs"]), &own, &seen);
        assert_eq!(watched.len(), MAX_PREFIXES);
        assert_eq!(
            watched[..6],
            named(&[
                "src/task.rs",
                "gen/0.rs",
                "src/read.rs",
                "gen/1.rs",
                "gen/2.rs",
                "src/mine.rs"
            ])
        );
    }
}
