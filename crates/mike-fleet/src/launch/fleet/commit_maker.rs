use std::collections::HashMap;

use uuid::Uuid;

use super::watch::git;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';
const LINE: char = '\u{1d}';
const FORMAT: &str = "--format=%H%x1f%(trailers:key=Fleet-Seat,valueonly,separator=%x1d)%x1e";

#[derive(Debug, thiserror::Error)]
pub enum Unknown {
    #[error("git could not read the commits in {0}")]
    Commits(String),
    #[error("the record of who made them could not be read: {0}")]
    Record(#[from] PersistError),
}

impl Unknown {
    pub fn log(&self) {
        tracing::warn!(error = %self, "fleet: who made these commits is not known for now; nothing is told on it");
    }
}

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

async fn recorded(
    persist: Option<&PersistHandle>,
    commits: &[Made],
) -> Result<HashMap<String, Maker>, PersistError> {
    let Some(persist) = persist else {
        return Ok(HashMap::new());
    };
    let shas: Vec<String> = commits.iter().map(|commit| commit.sha.clone()).collect();
    persist.fleet().commit_makers(&shas).await
}

pub async fn made(
    persist: Option<&PersistHandle>,
    repo: &str,
    range: &[&str],
) -> Result<Vec<Made>, Unknown> {
    let mut args = vec!["log", FORMAT];
    args.extend_from_slice(range);
    let raw = git(repo, &args, None)
        .await
        .ok_or_else(|| Unknown::Commits(repo.to_string()))?;
    let mut commits = from_old_lines(&String::from_utf8_lossy(&raw));
    let mut known = recorded(persist, &commits).await?;
    for commit in &mut commits {
        if let Some(maker) = known.remove(&commit.sha) {
            commit.maker = Some(maker.with_seat_from(commit.maker.take()));
        }
    }
    Ok(commits)
}

pub async fn maker(
    persist: Option<&PersistHandle>,
    repo: &str,
    sha: &str,
) -> Result<Option<Maker>, Unknown> {
    let commits = made(persist, repo, &["-n", "1", sha]).await?;
    Ok(commits.into_iter().next().and_then(|commit| commit.maker))
}

#[cfg(test)]
#[path = "commit_maker_tests.rs"]
mod tests;
