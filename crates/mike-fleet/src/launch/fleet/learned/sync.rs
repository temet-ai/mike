use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::example::{Case, Found, run_of, sessions_behind};
use super::needs_operator::Settler;
use super::origins::{ORIGINS, Origin};
use super::{
    caveats, docs_pass, effort, exceptions, gate_blame, leaf_checks, needs_operator, outcome,
    remedy, rewritten, solver, stop, stop_reported, triage, triage_persisted, triage_retry, wake,
    woken,
};
use crate::llm::decisions;
use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{
    NewExample, SyncScope, Synced, made_from, origin_there, upsert_examples,
};
use crate::llm::decisions::trace::{Delivery, Observation, Seen, confirm, observe};
use crate::store::persistence::fleet::learned::SeatOfRun;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const EFFECTS_FROM: Duration = Duration::days(3);
const OBSERVED_AT_ONCE: usize = 500;

fn unread(source: &str) -> Result<Found, PersistError> {
    Err(PersistError::DataInvariant(format!(
        "no fleet evidence is read from {source}"
    )))
}

async fn from_checks(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    match source {
        triage::SOURCE => triage::find(persist, since).await,
        triage_persisted::SOURCE => triage_persisted::find(persist, since).await,
        triage_retry::SOURCE => triage_retry::find(persist, since).await,
        leaf_checks::SOURCE => leaf_checks::find(persist, since).await,
        leaf_checks::BEFORE => leaf_checks::find_before(persist, since).await,
        caveats::SOURCE => caveats::find(persist, since).await,
        gate_blame::SOURCE => gate_blame::find(persist, since).await,
        remedy::SOURCE => remedy::find(persist, since).await,
        solver::SOURCE => solver::find(persist, since).await,
        unknown => unread(unknown),
    }
}

async fn from_seats(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    match source {
        stop::SOURCE | stop::OWN_WORK => stop::find(persist, since, source).await,
        stop_reported::SOURCE => stop_reported::find(persist, since).await,
        wake::SOURCE => wake::find(persist, since).await,
        woken::SOURCE => woken::find(persist, since).await,
        effort::SOURCE => effort::find(persist, since).await,
        unknown => unread(unknown),
    }
}

async fn from_the_operator(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    let settler = match source {
        needs_operator::IN_HIS_WORDS => {
            return needs_operator::find_his_words(persist, since).await;
        }
        needs_operator::BY_NAME => Settler::CoordinatorByName,
        needs_operator::BY_COORDINATOR => Settler::Coordinator,
        needs_operator::BY_OPERATOR => Settler::Operator,
        unknown => return unread(unknown),
    };
    needs_operator::find(persist, since, settler).await
}

async fn from_the_code(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    match source {
        rewritten::REWORDED | rewritten::SPLIT => rewritten::find(persist, since, source).await,
        exceptions::ACCEPTED | exceptions::REVERSED => {
            exceptions::find(persist, since, source).await
        }
        docs_pass::FOLLOWED | docs_pass::UNCHANGED => docs_pass::find(persist, since, source).await,
        unknown => unread(unknown),
    }
}

async fn find(
    persist: &PersistHandle,
    origin: &Origin,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    let source = origin.source;
    match origin.point {
        "fleet_triage" | "leaf_judge" | "gate_blame" | "problem_solver" => {
            from_checks(persist, source, since).await
        }
        "fleet_stop_check" | "fleet_wake_check" | "fleet_effort" => {
            from_seats(persist, source, since).await
        }
        "needs_operator" => from_the_operator(persist, source, since).await,
        "fleet_commit_message" | "code_finding_keep" | "docs_agent" => {
            from_the_code(persist, source, since).await
        }
        _ => unread(source),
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
        source_version: origin.version,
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
        source_version: origin.version,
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

async fn no_longer_shown(
    persist: &PersistHandle,
    scope: &SyncScope,
    read_here: &BTreeSet<String>,
    examples: &[NewExample],
) -> Result<Vec<i64>, PersistError> {
    let given: BTreeSet<(&str, &str)> = examples
        .iter()
        .map(|example| (example.item_key.as_str(), example.source_key.as_str()))
        .collect();
    let items: Vec<String> = read_here.iter().cloned().collect();
    let standing = persist.fleet().learned_from(scope, &items).await?;
    Ok(standing
        .into_iter()
        .filter(|(_, item, event)| !given.contains(&(item.as_str(), event.as_str())))
        .map(|(id, _, _)| id)
        .collect())
}

async fn observe_all(
    persist: &PersistHandle,
    origin: &Origin,
    found: &Found,
) -> Result<(), PersistError> {
    let settled = found.cases.iter().map(|case| (case, Seen::Settled));
    let excluded = found.ruled_out.iter().map(|case| (case, Seen::Excluded));
    let seen: Vec<Observation> = settled
        .chain(excluded)
        .map(|(case, state)| observation(origin, case, state))
        .collect();
    for some in seen.chunks(OBSERVED_AT_ONCE) {
        observe(persist, some).await?;
    }
    Ok(())
}

async fn store_examples(
    persist: &PersistHandle,
    scope: &SyncScope,
    read_here: Option<&BTreeSet<String>>,
    examples: &[NewExample],
) -> Result<Synced, PersistError> {
    let Some(read_here) = read_here else {
        return decisions::store(persist)
            .sync_learning_examples(scope, examples)
            .await;
    };
    let gone = no_longer_shown(persist, scope, read_here, examples).await?;
    let withdrawn = persist.fleet().withdraw_learned(&gone).await?;
    let written = upsert_examples(persist, examples).await?;
    Ok(Synced {
        withdrawn,
        ..written
    })
}

async fn examples_again(
    persist: &PersistHandle,
    origin: &Origin,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let mut found = find(persist, origin, since).await?.distinct();
    let seats = seats_behind(persist, &mut found).await?;
    let unanswered = found.cases.into_iter().map(|case| Case {
        incumbent: None,
        ..case
    });
    Ok(unanswered
        .map(|case| example(origin, case, &seats))
        .collect())
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let mut found = Vec::new();
    for origin in ORIGINS.iter().filter(|origin| origin.teaches) {
        let of_origin: Vec<Example> = wanted
            .iter()
            .filter(|one| {
                (one.source.as_str(), one.source_version) == (origin.source, origin.version)
            })
            .cloned()
            .collect();
        if let Some(since) = earliest(&of_origin, origin.point) {
            found.extend(examples_again(persist, origin, since).await?);
        }
    }
    Ok(found)
}

async fn keep(persist: &PersistHandle, origin: &Origin) -> Result<Synced, PersistError> {
    let since = Utc::now() - origin.look_back();
    let mut found = find(persist, origin, since).await?.distinct();
    observe_all(persist, origin, &found).await?;
    let seats = seats_behind(persist, &mut found).await?;
    let examples: Vec<NewExample> = found
        .cases
        .into_iter()
        .map(|case| example(origin, case, &seats))
        .collect();
    let scope = SyncScope {
        point: origin.point.to_owned(),
        source: origin.source.to_owned(),
        source_version: origin.version,
        since,
    };
    let synced = store_examples(persist, &scope, found.read_here.as_ref(), &examples).await?;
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
    let mut all = Synced::default();
    let mut failed = Vec::new();
    for origin in &ORIGINS {
        match told(keep(persist, origin).await, origin.source) {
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
