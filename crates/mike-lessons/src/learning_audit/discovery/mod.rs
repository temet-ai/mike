use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;

use super::fetch::Window;
use crate::store::persistence::PersistHandle;

mod assemble;
mod checks;
mod detours;
mod evidence;
mod overtaken;
mod recoveries;
mod shell;
mod steps;

#[cfg(test)]
mod assemble_tests;
#[cfg(test)]
mod checks_tests;
#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod detours_tests;
#[cfg(test)]
mod evidence_tests;
#[cfg(test)]
mod overtaken_tests;
#[cfg(test)]
mod recoveries_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod test_steps;

#[cfg(test)]
pub(super) use overtaken::LaterResult;
pub(super) use overtaken::{Overtaken, Sign, overtaken};

use assemble::{Found, session_discoveries};
use evidence::SupplyQuestion;

const SESSIONS_PER_READ: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Signal {
    RecoveredCheck,
    OtherRoute,
    CleanSuccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct EarlierLesson {
    pub(crate) lesson_id: i64,
    pub(crate) later_supplies: i64,
    pub(crate) later_sessions: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Discovery {
    pub(crate) project_id: i64,
    pub(crate) session_id: i64,
    pub(crate) turn_id: i64,
    pub(crate) request_id: i64,
    pub(crate) kind: String,
    pub(crate) request_ids: Vec<i64>,
    pub(crate) signal: Signal,
    pub(crate) project: String,
    pub(crate) session_uuid: String,
    pub(crate) actor: &'static str,
    pub(crate) agent_instance_id: Option<i64>,
    pub(crate) check: Option<&'static str>,
    pub(crate) failed_runs: usize,
    pub(crate) hidden_failures: usize,
    pub(crate) changes: usize,
    pub(crate) steps: usize,
    pub(crate) turns: usize,
    pub(crate) passed: Option<i64>,
    pub(crate) reaction: Option<String>,
    pub(crate) more_in_turn: usize,
    pub(crate) earlier_lessons: Vec<EarlierLesson>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Survey {
    #[serde(skip)]
    pub(super) discoveries: Vec<Discovery>,
    pub(super) sessions_read: usize,
    pub(super) quick_fixes: usize,
    pub(super) already_saved: usize,
}

impl Survey {
    fn add(&mut self, found: Found) {
        self.discoveries.extend(found.discoveries);
        self.quick_fixes += found.quick_fixes;
        self.already_saved += found.already_saved;
    }
}

async fn count_later_supplies(
    pool: &PgPool,
    discoveries: &mut [Discovery],
    until: DateTime<Utc>,
) -> Result<()> {
    let asked: BTreeSet<(i64, i64, i64)> = discoveries
        .iter()
        .flat_map(|found| {
            found
                .earlier_lessons
                .iter()
                .map(|lesson| (lesson.lesson_id, found.session_id, found.request_id))
        })
        .collect();
    let asked: Vec<SupplyQuestion> = asked
        .into_iter()
        .map(|(lesson_id, session_id, after_request_id)| SupplyQuestion {
            lesson_id,
            session_id,
            after_request_id,
        })
        .collect();
    let counted: BTreeMap<(i64, i64), (i64, i64)> = evidence::later_supplies(pool, &asked, until)
        .await?
        .into_iter()
        .map(|row| {
            (
                (row.lesson_id, row.after_request_id),
                (row.supplies, row.sessions),
            )
        })
        .collect();
    for found in discoveries {
        for lesson in &mut found.earlier_lessons {
            let (supplies, sessions) = counted
                .get(&(lesson.lesson_id, found.request_id))
                .copied()
                .unwrap_or_default();
            lesson.later_supplies = supplies;
            lesson.later_sessions = sessions;
        }
    }
    Ok(())
}

pub(super) async fn survey(pool: &PgPool, window: &Window) -> Result<Survey> {
    let spans = evidence::active_spans(pool, window).await?;
    let mut survey = Survey {
        sessions_read: spans.len(),
        ..Survey::default()
    };
    for spans in spans.chunks(SESSIONS_PER_READ) {
        for session in evidence::read(pool, spans).await?.into_values() {
            survey.add(session_discoveries(&session, window));
        }
    }
    count_later_supplies(pool, &mut survey.discoveries, window.end).await?;
    survey.discoveries.sort_by_key(|found| {
        (
            found.signal,
            std::cmp::Reverse(found.steps),
            found.request_id,
        )
    });
    Ok(survey)
}

pub(crate) async fn discover(
    handle: &PersistHandle,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Vec<Discovery>> {
    Ok(survey(handle.pool(), &Window { start, end })
        .await?
        .discoveries)
}
