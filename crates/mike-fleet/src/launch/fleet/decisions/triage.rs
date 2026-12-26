use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::FleetDecisions;
use super::config::{Mode, Point};
use super::failure_text::{cleaned, failing_tests, first_error, focused};
use super::triage_history::{History, earlier};
use super::triage_rules::{Action, Triage, by_rules};
use crate::launch::fleet::learned::outcome::{self, by_rule, came_to, done, picked};
use crate::launch::fleet::learned::{self, learning};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::ItemEffect;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::TreeCheckRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;

pub const QUESTION_SET: &str = "fleet_triage_v3";
pub const OUTPUT_BYTES: usize = 4000;
pub const NEXT_STEP: &str = "next_step";
const TESTS_NAMED: usize = 12;

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(
        NEXT_STEP.to_owned(),
        choice(
            "A check failed. What does its output show?",
            &[
                (
                    "retry",
                    "Nothing is wrong with the code or the machine: a timeout, a lock or the network got in the way, and running it again may pass.",
                ),
                (
                    "fix_code",
                    "A test, a lint, a type check or a build failed because of the code: the seat has to change the code.",
                ),
                (
                    "fix_env",
                    "The check could not run: a tool, module or file is missing, a permission is refused, the disk is full or a service is down.",
                ),
            ],
        ),
    )])
}

pub fn state(row: &TreeCheckRow, history: &History) -> Value {
    let output = cleaned(&row.output);
    let failing: Vec<String> = failing_tests(&output)
        .into_iter()
        .take(TESTS_NAMED)
        .collect();
    json!({
        "command": cleaned(&row.command),
        "exit_code": row.exit_code,
        "first_error": first_error(&output),
        "failing_tests": failing,
        "history": history.state(),
        "output": focused(&output, OUTPUT_BYTES),
    })
}

fn likeliest(asked: &Asked, history: &History) -> Option<(Action, f64)> {
    let (picked, probability) = asked.choice(NEXT_STEP)?;
    let action = Action::from_key(picked)?;
    if history.allows(action) {
        return Some((action, probability));
    }
    let Some(Answer::Choice { probabilities, .. }) = asked.answers.get(NEXT_STEP) else {
        return None;
    };
    probabilities
        .iter()
        .filter_map(|(key, p)| Some((Action::from_key(key)?, *p)))
        .filter(|(action, _)| history.allows(*action))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

pub fn compose(asked: &Asked, history: &History) -> Option<(Triage, f64)> {
    if asked.failed() {
        return None;
    }
    let (action, probability) = likeliest(asked, history)?;
    let repeated = if history.allows(Action::Retry) {
        ""
    } else {
        "; it already failed the same way on these files, so another run of it will not help"
    };
    Some((
        Triage {
            action,
            reason: format!(
                "the decision model's reading of the output, {:.0}% sure{repeated}",
                probability * 100.0
            ),
            by: "model",
        },
        probability,
    ))
}

fn subject_of(row: &TreeCheckRow) -> DecisionSubject {
    DecisionSubject {
        check_receipt_id: Some(row.id),
        ..DecisionSubject::default()
    }
}

fn effect(row: &TreeCheckRow, action: &str) -> ItemEffect {
    came_to(
        NEXT_STEP,
        (outcome::RECEIPT, format!("receipt:{}", row.id)),
        action,
    )
}

async fn keep_what_the_rule_said(decider: &Decider, row: &TreeCheckRow, found: &Triage) {
    let facts = state(row, &History::default());
    let key = found.action.key();
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &facts,
        &questions(),
        &subject_of(row),
        by_rule("check_output_pattern", [(NEXT_STEP, picked(key))]),
    );
    let verdict = asked.composed(json!({"triage": key}));
    let applied = done(decider, "chosen");
    decider
        .mark_items(&asked, verdict, applied, &[effect(row, applied)])
        .await;
}

async fn jev_step(decider: &Decider, row: &TreeCheckRow) -> Option<Triage> {
    let subject = subject_of(row);
    let history = earlier(decider.persist(), row).await;
    let facts = state(row, &history);
    let known = BTreeMap::from([(NEXT_STEP.to_owned(), learned::triage::features(&facts))]);
    let asked = decider
        .ask(
            QUESTION_SET,
            learning(facts, known),
            questions(),
            subject,
            json!({}),
        )
        .await;
    let composed = compose(&asked, &history);
    let score = composed.as_ref().map_or(1.0, |(_, p)| *p);
    let action = composed.as_ref().map(|(triage, _)| triage.action.key());
    let verdict = json!({"score": score, "triage": action});
    if !decider.applies() {
        decider.mark(&asked, asked.composed(verdict), "none").await;
        return None;
    }
    let applied = if composed.is_some() { "chosen" } else { "none" };
    let mut effect = effect(row, applied);
    effect.effective = action.map(Value::from);
    effect.overridden_by = (asked.choice(NEXT_STEP).map(|(key, _)| key) != action)
        .then(|| "repeated_failure".to_owned());
    decider
        .mark_items(&asked, asked.composed(verdict), applied, &[effect])
        .await;
    composed.map(|(triage, _)| triage)
}

pub async fn triage(
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    row: &TreeCheckRow,
) -> Option<Triage> {
    if row.finished_at.is_none() || row.passed() {
        return None;
    }
    let decider = decisions.and_then(|d| d.decider(Point::Triage, mode));
    if let Some(found) = by_rules(row.exit_code, &row.output) {
        if let Some(decider) = &decider {
            keep_what_the_rule_said(decider, row, &found).await;
        }
        return Some(found);
    }
    jev_step(&decider?, row).await
}

pub async fn store(
    persist: &PersistHandle,
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    row: &TreeCheckRow,
) {
    let Some(found) = triage(decisions, mode, row).await else {
        return;
    };
    if let Err(error) = persist
        .fleet()
        .set_tree_check_triage(row.id, &found.line())
        .await
    {
        tracing::warn!(%error, receipt = row.id, "fleet: could not store the check triage");
    }
}

#[cfg(test)]
#[path = "triage_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "triage_db_tests.rs"]
mod db_tests;
