use std::time::Duration;

use serde_json::json;
use tokio::time::Instant;

use super::super::effort_queue::{self, MAX_TRIES, Reply};
use super::super::{FleetDecisions, Mode, Point};
use super::{
    LABEL_AT, Label, answered, compose, decided_by, observe, questions, settle_by_tools, state,
    step_key,
};
use crate::base_state::BaseState;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::learned::outcome::{self, acting_on, came_to};
use crate::launch::fleet::learned::{self, learning};
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, Trace, passed_over};
use crate::observability::spans::spawn_detached;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::FleetRow;
use crate::store::persistence::fleet::effort::{Labelled, Unlabelled};
use crate::store::persistence::fleet_repo::FleetPersist as _;

pub(super) const LAST_PASS: Duration = Duration::from_secs(10);
const OUT_OF_TIME: &str = "the last pass over the effort labels ran out of time";

#[derive(Clone, Copy)]
struct Limits {
    max_tries: u32,
    until: Option<Instant>,
}

struct Round {
    labelled: usize,
    reply: Option<Reply>,
}

fn reply_of(asked: &Asked, is_complete: bool) -> Reply {
    if asked.next_would_fail() {
        Reply::Outage
    } else if is_complete {
        Reply::Answered
    } else {
        Reply::Unanswered
    }
}

fn was_sent(asked: &Asked) -> bool {
    asked.error.is_none() || asked.record_id.is_some()
}

fn traced(step: &Unlabelled) -> (String, ItemTrace) {
    let item = ItemTrace {
        request_id: Some(step.request_id),
        ..ItemTrace::of(format!("request:{}", step.request_id))
    };
    (step_key(step.request_id), item)
}

fn effects(asked: &Asked, steps: &[Unlabelled]) -> Vec<ItemEffect> {
    let found = answered(asked, steps);
    steps
        .iter()
        .map(|step| {
            let id = step.request_id;
            let label = found.iter().find(|(of, _, _)| *of == id);
            let action = match label {
                Some((_, _, p)) if *p >= LABEL_AT => "labelled",
                Some(_) => "unsure",
                None => "none",
            };
            let said = label
                .filter(|(_, _, p)| *p >= LABEL_AT)
                .map(|(_, label, _)| label.as_str().to_owned());
            let place = (outcome::EFFORT, format!("request:{id}"));
            acting_on(said, came_to(&step_key(id), place, action))
        })
        .collect()
}

async fn answer_until(
    decider: &Decider,
    steps: &[Unlabelled],
    fleet_id: i64,
    until: Option<Instant>,
) -> Asked {
    let subject = DecisionSubject {
        fleet_run_id: Some(fleet_id),
        trace: Trace {
            items: steps.iter().map(traced).collect(),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    };
    let (caller, state, questions) = (decider.clone(), state(steps), questions(steps));
    let known = learned::effort::by_question(&state, questions.keys());
    let state = learning(state, known);
    let call = async move {
        caller
            .ask(super::QUESTION_SET, state, questions, subject, json!({}))
            .await
    };
    let Some(until) = until else {
        return call.await;
    };
    match tokio::time::timeout_at(until, spawn_detached(call)).await {
        Ok(Ok(asked)) => asked,
        Ok(Err(error)) => Asked::failed_with(&error.to_string()),
        Err(_) => Asked::failed_with(OUT_OF_TIME),
    }
}

async fn ask(
    decider: &Decider,
    steps: &[Unlabelled],
    fleet_id: i64,
    until: Option<Instant>,
) -> Asked {
    let asked = answer_until(decider, steps, fleet_id, until).await;
    let chosen = compose(&asked, steps);
    let (score, applied) = if chosen.is_empty() {
        (1.0, "none")
    } else {
        let sum = chosen.iter().map(|(_, _, p)| p).sum::<f64>();
        (sum / chosen.len() as f64, "labelled")
    };
    decider
        .mark_items(
            &asked,
            asked.composed(json!({"score": score})),
            applied,
            &effects(&asked, steps),
        )
        .await;
    asked
}

async fn store(persist: &PersistHandle, asked: &Asked, found: &[(i64, Label, f64)]) -> usize {
    let labelled: Vec<Labelled> = found
        .iter()
        .map(|(id, label, p)| Labelled {
            request_id: *id,
            label: label.as_str().to_owned(),
            decided_by: decided_by(*p).to_owned(),
            record_id: asked.record_id,
        })
        .collect();
    persist
        .fleet()
        .label_request_efforts(&labelled)
        .await
        .map_or(0, |n| n as usize)
}

async fn ask_next(
    decider: &Decider,
    persist: &PersistHandle,
    (run, fleet_id): (&str, i64),
    limits: Limits,
) -> Round {
    let rows = effort_queue::with(run, |queue| queue.rows_to_read());
    let steps = persist
        .fleet()
        .unlabelled_efforts(run, rows)
        .await
        .unwrap_or_default();
    let (settled, steps) = settle_by_tools(persist, steps).await;
    passed_over(persist, decider.point, "the_tools_settle_it", settled);
    let steps = effort_queue::with(run, |queue| queue.pick(steps, limits.max_tries));
    if steps.is_empty() {
        return Round {
            labelled: settled,
            reply: None,
        };
    }
    let asked = ask(decider, &steps, fleet_id, limits.until).await;
    let found = answered(&asked, &steps);
    let done: Vec<i64> = found.iter().map(|(id, _, _)| *id).collect();
    let left: Vec<i64> = steps
        .iter()
        .map(|step| step.request_id)
        .filter(|id| was_sent(&asked) && !done.contains(id))
        .collect();
    let reply = reply_of(&asked, done.len() == steps.len());
    effort_queue::with(run, |queue| {
        queue.settle(reply, &done, &left, Instant::now());
    });
    Round {
        labelled: settled + store(persist, &asked, &found).await,
        reply: Some(reply),
    }
}

fn applying(decisions: Option<&FleetDecisions>, mode: Mode) -> Option<Decider> {
    decisions
        .and_then(|d| d.decider(Point::Effort, mode))
        .filter(Decider::applies)
}

pub async fn label_pass(
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    persist: &PersistHandle,
    fleet: (&str, i64),
) -> usize {
    let Some(decider) = applying(decisions, mode) else {
        return 0;
    };
    if !effort_queue::with(fleet.0, |queue| queue.due(Instant::now())) {
        return 0;
    }
    let limits = Limits {
        max_tries: MAX_TRIES,
        until: None,
    };
    ask_next(&decider, persist, fleet, limits).await.labelled
}

pub async fn label_rest(
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    persist: &PersistHandle,
    fleet: (&str, i64),
) -> usize {
    let Some(decider) = applying(decisions, mode) else {
        return 0;
    };
    let until = Instant::now() + LAST_PASS;
    let limits = Limits {
        max_tries: MAX_TRIES + 1,
        until: Some(until),
    };
    let mut labelled = 0;
    while Instant::now() < until {
        let round = ask_next(&decider, persist, fleet, limits).await;
        labelled += round.labelled;
        match round.reply {
            Some(Reply::Outage) => break,
            None if round.labelled == 0 => break,
            _ => {}
        }
    }
    labelled
}

pub async fn finish(state: &BaseState, persist: &PersistHandle, row: &FleetRow) {
    let Some(run) = row.run_id.as_deref() else {
        return;
    };
    let def = FleetDefinition::from_value(&row.definition).unwrap_or_default();
    observe(persist, run).await;
    let mode = def.decision_mode(Point::Effort, None);
    let decisions = FleetDecisions::from_state(state);
    let labelled = label_rest(decisions.as_ref(), mode, persist, (run, row.id)).await;
    effort_queue::forget(run);
    if labelled > 0 {
        tracing::info!(
            run,
            labelled,
            "fleet: labelled the steps left when the fleet ended"
        );
    }
}
