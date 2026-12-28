use std::collections::HashMap;

use uuid::Uuid;

use super::watch::git;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;

const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';
const LINE: char = '\u{1d}';
const FORMAT: &str = "--format=%H%x1f%(trailers:key=Fleet-Seat,valueonly,separator=%x1d)%x1e";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maker {
    pub session: Uuid,
    pub seat: Option<String>,
}

impl Maker {
    fn with_seat_from(mut self, line: Option<Maker>) -> Self {
        if self.seat.is_none() {
            self.seat = line
                .filter(|line| line.session == self.session)
                .and_then(|line| line.seat);
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub sha: String,
    pub maker: Option<Maker>,
}

pub fn from_old_lines(log: &str) -> Vec<Made> {
    log.split(RECORD)
        .filter_map(|record| {
            let (sha, lines) = record.trim().split_once(FIELD)?;
            Some(Made {
                sha: sha.trim().to_string(),
                maker: lines.split(LINE).find_map(old_line),
            })
        })
        .collect()
}

fn old_line(line: &str) -> Option<Maker> {
    let (seat, rest) = line.trim().rsplit_once('(')?;
    let session = rest.trim_end_matches(')').trim().parse().ok()?;
    let seat = seat.trim();
    Some(Maker {
        session,
        seat: (!seat.is_empty()).then(|| seat.to_string()),
    })
}

async fn recorded(persist: Option<&PersistHandle>, commits: &[Made]) -> HashMap<String, Maker> {
    let Some(persist) = persist else {
        return HashMap::new();
    };
    let shas: Vec<String> = commits.iter().map(|commit| commit.sha.clone()).collect();
    match persist.fleet().commit_makers(&shas).await {
        Ok(makers) => makers,
        Err(err) => {
            tracing::warn!(error = %err, "fleet: who made these commits could not be read; only the old line in a message is used");
            HashMap::new()
        }
    }
}

pub async fn made(
    persist: Option<&PersistHandle>,
    repo: &str,
    range: &[&str],
) -> Option<Vec<Made>> {
    let mut args = vec!["log", FORMAT];
    args.extend_from_slice(range);
    let raw = git(repo, &args, None).await?;
    let mut commits = from_old_lines(&String::from_utf8_lossy(&raw));
    let mut known = recorded(persist, &commits).await;
    for commit in &mut commits {
        if let Some(maker) = known.remove(&commit.sha) {
            commit.maker = Some(maker.with_seat_from(commit.maker.take()));
        }
    }
    Some(commits)
}

pub async fn maker(persist: Option<&PersistHandle>, repo: &str, sha: &str) -> Option<Maker> {
    made(persist, repo, &["-n", "1", sha])
        .await?
        .into_iter()
        .next()?
        .maker
}

#[cfg(test)]
#[path = "commit_maker_tests.rs"]
mod tests;
