use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::example::{Case, Found, run_of, sessions_behind};
use super::needs_operator::Settler;
use super::outcome;
use super::{effort, gate_blame, leaf_checks, needs_operator, solver, stop, triage, wake};
use crate::launch::fleet::decisions::{
    effort as effort_point, stop as stop_point, triage as triage_point, wake as wake_point,
};
use crate::launch::fleet::leaves::{judge_jev, solver_jev};
use crate::launch::fleet::{gate_blame_jev, operator_route};
use crate::llm::decisions;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from, origin_there};
use crate::llm::decisions::trace::{Delivery, Observation, Seen, confirm, observe};
use crate::store::persistence::fleet::learned::SeatOfRun;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const LOOK_BACK: Duration = Duration::days(120);
const EFFECTS_FROM: Duration = Duration::days(3);
const OBSERVED_AT_ONCE: usize = 500;
const VERSION: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    pub point: &'static str,
    pub variant: &'static str,
    pub source: &'static str,
    pub writer: &'static str,
    pub teaches: bool,
}

impl Origin {
    const fn that_teaches(self) -> Self {
        Self {
            teaches: true,
            ..self
        }
    }
}

const fn origin(
    point: &'static str,
    variant: &'static str,
    source: &'static str,
    writer: &'static str,
) -> Origin {
    Origin {
        point,
        variant,
        source,
        writer,
        teaches: false,
    }
}

pub const ORIGINS: [Origin; 12] = [
    origin(
        "fleet_triage",
        triage_point::QUESTION_SET,
        triage::SOURCE,
        "code",
    )
    .that_teaches(),
    origin(
        "fleet_stop_check",
        stop_point::QUESTION_SET,
        stop::SOURCE,
        "session",
    ),
    origin(
        "fleet_stop_check",
        stop_point::QUESTION_SET,
        stop::OWN_WORK,
        "code",
    ),
    origin(
        "fleet_wake_check",
        wake_point::QUESTION_SET,
        wake::SOURCE,
        "session",
    ),
    origin(
        operator_route::POINT,
        operator_route::QUESTION_SET,
        needs_operator::BY_NAME,
        "session",
    )
    .that_teaches(),
    origin(
        operator_route::POINT,
        operator_route::QUESTION_SET,
        needs_operator::BY_COORDINATOR,
        "session",
    ),
    origin(
        operator_route::POINT,
        operator_route::QUESTION_SET,
        needs_operator::BY_OPERATOR,
        "operator",
    ),
    origin(
        "fleet_effort",
        effort_point::QUESTION_SET,
        effort::LANDED,
        "git",
    ),
    origin(
        "fleet_effort",
        effort_point::QUESTION_SET,
        effort::RELEASED,
        "code",
    ),
    origin(
        judge_jev::POINT,
        judge_jev::QUESTION_SET,
        leaf_checks::SOURCE,
        "code",
    )
    .that_teaches(),
    origin(
        gate_blame_jev::POINT,
        gate_blame_jev::QUESTION_SET,
        gate_blame::SOURCE,
        "code",
    )
    .that_teaches(),
    origin(
        solver_jev::POINT,
        solver_jev::QUESTION_SET,
        solver::SOURCE,
        "session",
    ),
];

async fn find(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    match source {
        triage::SOURCE => triage::find(persist, since).await,
        stop::SOURCE | stop::OWN_WORK => stop::find(persist, since, source).await,
        wake::SOURCE => wake::find(persist, since).await,
        needs_operator::BY_NAME => {
            needs_operator::find(persist, since, Settler::CoordinatorByName).await
        }
        needs_operator::BY_COORDINATOR => {
            needs_operator::find(persist, since, Settler::Coordinator).await
        }
        needs_operator::BY_OPERATOR => {
            needs_operator::find(persist, since, Settler::Operator).await
        }
        leaf_checks::SOURCE => leaf_checks::find(persist, since).await,
        gate_blame::SOURCE => gate_blame::find(persist, since).await,
        solver::SOURCE => solver::find(persist, since).await,
        landed_or_released => effort::find(persist, since, landed_or_released).await,
    }
}

pub fn example(origin: &Origin, case: Case, seats: &[SeatOfRun]) -> NewExample {
    let rows: Vec<Value> = sessions_behind(&case, seats)
        .into_iter()
        .map(|session| origin_there("session", session))
        .collect();
    let has_to_be_asked = origin.teaches && case.incumbent.is_none();
    let text = case.ask.filter(|_| has_to_be_asked);
    let text = text.unwrap_or_else(|| json!({}));
    NewExample {
        point: origin.point.to_owned(),
        variant: origin.variant.to_owned(),
        axis: case.axis.to_owned(),
        item_key: case.item,
        group_key: case.group,
        session_id: case.session_id,
        decided_at: case.decided_at,
        available_at: case.known_at,
        features: case.features.to_value(),
        target: case.target,
        incumbent: case.incumbent,
        ask: Some(made_from(text, rows)),
        writer: origin.writer.to_owned(),
        source: origin.source.to_owned(),
        source_version: VERSION,
        source_key: case.event,
    }
}

pub fn observation(origin: &Origin, case: &Case, state: Seen) -> Observation {
    Observation {
        point: origin.point.to_owned(),
        axis: case.axis.to_owned(),
        item_key: case.item.clone(),
        state,
        value: Some(case.target.clone()),
        writer: origin.writer,
        source: origin.source,
        source_version: VERSION,
        source_key: case.event.clone(),
        assisted: false,
        partial: true,
        observed_at: case.known_at,
        available_at: case.known_at,
        detail: json!({}),
        withdrawn: false,
    }
}

async fn seats_behind(
    persist: &PersistHandle,
    found: &mut Found,
) -> Result<Vec<SeatOfRun>, PersistError> {
    let shared = found.cases.iter().filter(|case| case.session_id.is_none());
    let runs: BTreeSet<String> = shared.map(|case| run_of(&case.group).to_owned()).collect();
    let seats = match runs.is_empty() {
        true => Vec::new(),
        false => {
            let runs: Vec<String> = runs.into_iter().collect();
            persist.fleet().seats_of_runs(&runs).await?
        }
    };
    let (traced, untraced): (Vec<Case>, Vec<Case>) = std::mem::take(&mut found.cases)
        .into_iter()
        .partition(|case| !sessions_behind(case, &seats).is_empty());
    for _ in &untraced {
        found.count("left out: no session is known that it could be taken back by");
    }
    found.cases = traced;
    Ok(seats)
}

async fn keep(
    persist: &PersistHandle,
    origin: &Origin,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let mut found = find(persist, origin.source, since).await?.distinct();
    let seen: Vec<Observation> = found
        .cases
        .iter()
        .map(|case| observation(origin, case, Seen::Settled))
        .chain(
            found
                .ruled_out
                .iter()
                .map(|case| observation(origin, case, Seen::Excluded)),
        )
        .collect();
    for some in seen.chunks(OBSERVED_AT_ONCE) {
        observe(persist, some).await?;
    }
    let scope = SyncScope {
        point: origin.point.to_owned(),
        source: origin.source.to_owned(),
        source_version: VERSION,
        since,
    };
    let seats = seats_behind(persist, &mut found).await?;
    let examples: Vec<NewExample> = found
        .cases
        .into_iter()
        .map(|case| example(origin, case, &seats))
        .collect();
    let synced = decisions::store(persist)
        .sync_learning_examples(&scope, &examples)
        .await?;
    tracing::info!(
        point = origin.point,
        source = origin.source,
        funnel = ?found.funnel,
        added = synced.added,
        revised = synced.revised,
        withdrawn = synced.withdrawn,
        refused = synced.refused,
        "fleet: settled past decisions from what followed them"
    );
    Ok(synced)
}

fn consumer(name: &str) -> Option<&'static str> {
    [
        outcome::RECEIPT,
        outcome::VERDICT,
        outcome::MAIL,
        outcome::OPERATOR,
        outcome::EFFORT,
        outcome::FINDING,
        outcome::COMMIT,
        outcome::PROBLEM,
        outcome::STOP,
        outcome::GATE,
    ]
    .into_iter()
    .find(|known| *known == name)
}

async fn confirm_arrivals(persist: &PersistHandle) -> Result<u64, PersistError> {
    let arrived: Vec<Delivery> = persist
        .fleet()
        .effects_that_arrived(Utc::now() - EFFECTS_FROM)
        .await?
        .into_iter()
        .filter_map(|(name, destination, receipt, at)| {
            Some(Delivery::arrived(
                consumer(&name)?,
                destination,
                receipt,
                at,
            ))
        })
        .collect();
    confirm(persist, &arrived).await
}

fn told<T>(result: Result<T, PersistError>, source: &'static str) -> Result<T, &'static str> {
    result.map_err(|error| {
        tracing::warn!(source, %error, "fleet: evidence about past decisions could not be kept");
        source
    })
}

pub async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - LOOK_BACK;
    let mut all = Synced::default();
    let mut failed = Vec::new();
    for origin in &ORIGINS {
        match told(keep(persist, origin, since).await, origin.source) {
            Ok(synced) => all = all.and(synced),
            Err(source) => failed.push(source),
        }
    }
    failed.extend(told(confirm_arrivals(persist).await, "effects").err());
    if failed.is_empty() {
        Ok(all)
    } else {
        Err(PersistError::DataInvariant(format!(
            "no fleet evidence from {}",
            failed.join(", ")
        )))
    }
}

#[cfg(test)]
#[path = "sync_db_tests.rs"]
mod db_tests;
