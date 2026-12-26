use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::first_ten::{ResultGrade, Scored};
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::this_answer::this_answer;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, SourceRef, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::search_events::numbers::{Graded, of_result};
use crate::search_events::sources::behind;
use crate::semantic::unanswered::Unanswered;

pub const POINT: &str = "search_grade";
pub const QUESTION_SET: &str = "search_grade_v1";
pub const MIN_RELEVANT: f64 = 0.5;
pub const CONSUMER: &str = "search_tuner";
const TEXT_CHARS: usize = 500;
const QUERY_CHARS: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoAnswer {
    ThisSearch,
    AnySearch,
}

pub struct SearchJev {
    decider: Decider,
    pub(super) unanswered: Unanswered,
    left: AtomicUsize,
    tripped: AtomicBool,
}

impl SearchJev {
    pub async fn open(env: Option<&DecisionEnv>, max_calls: usize) -> Option<Self> {
        let decider = env?.decider(POINT)?;
        Some(Self {
            unanswered: Unanswered::read(Some(&decider)).await,
            decider,
            left: AtomicUsize::new(max_calls),
            tripped: AtomicBool::new(false),
        })
    }

    fn not_asked(&self, event_id: i64) -> Result<(), NoAnswer> {
        if self.unanswered.tries(event_id) > 0 {
            Err(NoAnswer::ThisSearch)
        } else {
            Ok(())
        }
    }

    fn no_answer(&self, asked: &Asked) -> Result<(), NoAnswer> {
        match (self.decider.applies(), asked.next_would_fail()) {
            (false, _) => Ok(()),
            (true, false) => Err(NoAnswer::ThisSearch),
            (true, true) => Err(NoAnswer::AnySearch),
        }
    }

    fn take(&self) -> bool {
        if self.tripped.load(Ordering::Relaxed) {
            return false;
        }
        self.left
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    }
}

pub fn question_key(position: usize) -> String {
    format!("result_{position}")
}

pub fn is_relevant(probability: f64) -> bool {
    probability >= MIN_RELEVANT
}

pub fn effective_relevance(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some(is_relevant(answer.noul()?).to_string())
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: "result_*",
        version: 1,
        effective: effective_relevance,
    }]
}

pub struct Shown<'a> {
    pub position: usize,
    pub reference: &'a str,
    pub text: &'a str,
    pub query_score: Option<f64>,
    pub turn_score: Option<f64>,
}

pub fn questions(shown: &[Shown<'_>], has_turn: bool) -> BTreeMap<String, Question> {
    let ask = if has_turn {
        "Does the result answer the search query, or the question the operator asked in the turn?"
    } else {
        "Does the result answer the search query?"
    };
    shown
        .iter()
        .map(|s| {
            (
                question_key(s.position),
                noul(
                    &format!("{ask} (result {})", s.position),
                    "the result contains what the query or the turn needs",
                    "the result is about something else or only shares words with the query",
                ),
            )
        })
        .collect()
}

pub fn state(query: &str, turn_prompt: Option<&str>, shown: &[Shown<'_>]) -> Value {
    json!({
        "query": head_chars(query, QUERY_CHARS),
        "turn_prompt": turn_prompt.map(|t| head_chars(t, QUERY_CHARS)),
        "results": shown
            .iter()
            .map(|s| json!({
                "position": s.position,
                "text": head_chars(s.text, TEXT_CHARS),
                "reranker_score_for_query": s.query_score,
                "reranker_score_for_turn": s.turn_score,
            }))
            .collect::<Vec<_>>(),
    })
}

pub fn compose(asked: &Asked, shown: &[Shown<'_>]) -> Option<Vec<(usize, f64)>> {
    if asked.failed() {
        return None;
    }
    shown
        .iter()
        .map(|s| Some((s.position, asked.noul(&question_key(s.position))?)))
        .collect()
}

fn mean_applied(answers: &[(usize, f64)]) -> f64 {
    if answers.is_empty() {
        return 0.0;
    }
    answers
        .iter()
        .map(|(_, p)| if is_relevant(*p) { *p } else { 1.0 - *p })
        .sum::<f64>()
        / answers.len() as f64
}

fn shown_results<'a>(results: &'a [ResultGrade], texts: &[Option<&'a str>]) -> Vec<Shown<'a>> {
    results
        .iter()
        .zip(texts)
        .filter_map(|(r, text)| {
            Some(Shown {
                position: r.position,
                reference: &r.reference,
                text: (*text)?,
                query_score: r.query_score,
                turn_score: r.turn_score,
            })
        })
        .collect()
}

pub async fn grade(
    jev: &SearchJev,
    scored: &Scored<'_>,
    results: &mut [ResultGrade],
    texts: &[Option<&str>],
) -> Result<(), NoAnswer> {
    let shown = shown_results(results, texts);
    if shown.is_empty() {
        return Ok(());
    }
    if !jev.take() {
        return jev.not_asked(scored.event_id);
    }
    let references: Vec<String> = shown.iter().map(|s| s.reference.to_owned()).collect();
    let sources = behind(jev.decider.persist(), &references, None)
        .await
        .sources;
    let asked = jev
        .decider
        .ask(
            QUESTION_SET,
            with_numbers(
                state(scored.query, scored.turn_prompt, &shown),
                numbers(scored, &shown),
            ),
            questions(&shown, scored.turn_prompt.is_some()),
            subject(scored, &shown, sources),
            json!({ "min_relevant": MIN_RELEVANT }),
        )
        .await;
    if asked.next_would_fail() {
        jev.tripped.store(true, Ordering::Relaxed);
    }
    let answers = compose(&asked, &shown);
    mark(jev, &asked, (scored.event_id, &shown), answers.as_deref()).await;
    let Some(answers) = answers else {
        return jev.no_answer(&asked);
    };
    if !jev.decider.applies() {
        return Ok(());
    }
    label_used(jev, &asked, &answers, &used_positions(&shown, scored.used)).await;
    for (position, p) in &answers {
        if let Some(result) = results.iter_mut().find(|r| r.position == *position) {
            result.relevant = Some(is_relevant(*p));
        }
    }
    Ok(())
}

pub fn result_key(event_id: i64, reference: &str) -> String {
    format!("search_event:{event_id}/result:{reference}")
}

pub fn destination(event_id: i64) -> String {
    format!("search_grade:{event_id}")
}

fn subject(scored: &Scored<'_>, shown: &[Shown<'_>], sources: Vec<SourceRef>) -> DecisionSubject {
    let items = shown
        .iter()
        .map(|s| {
            let item = ItemTrace::of(result_key(scored.event_id, s.reference));
            (question_key(s.position), item)
        })
        .collect();
    let mut subject = scored.subject.clone();
    subject.trace = Trace {
        subject_key: Some(format!("search_event:{}", scored.event_id)),
        trigger: Some("overnight_grading"),
        feature_version: Some("search_numbers_1".to_owned()),
        items,
        sources,
        ..Trace::default()
    };
    subject
}

fn effects(
    event_id: i64,
    shown: &[Shown<'_>],
    answers: Option<&[(usize, f64)]>,
    applies: bool,
) -> Vec<ItemEffect> {
    shown
        .iter()
        .map(|s| {
            let answer = answers
                .and_then(|answers| answers.iter().find(|(position, _)| *position == s.position))
                .map(|(_, p)| is_relevant(*p));
            let action = match answer {
                Some(true) if applies => "graded_relevant",
                Some(false) if applies => "graded_irrelevant",
                _ => "none",
            };
            let mut effect = ItemEffect::new(question_key(s.position), CONSUMER, action);
            effect.effective = answer.map(|relevant| json!(relevant));
            effect.position = i32::try_from(s.position).ok();
            effect.destination = (action != "none").then(|| destination(event_id));
            effect
        })
        .collect()
}

fn numbers(scored: &Scored<'_>, shown: &[Shown<'_>]) -> Vec<(String, Value)> {
    shown
        .iter()
        .map(|s| {
            let result = Graded {
                position: s.position,
                text: s.text,
                query_score: s.query_score,
                turn_score: s.turn_score,
            };
            let numbers = of_result(scored.query, scored.turn_prompt, result);
            (question_key(s.position), numbers)
        })
        .collect()
}

async fn mark(
    jev: &SearchJev,
    asked: &Asked,
    (event_id, shown): (i64, &[Shown<'_>]),
    answers: Option<&[(usize, f64)]>,
) {
    let unanswered: Vec<i64> = answers.is_none().then_some(event_id).into_iter().collect();
    let verdict = json!({
        "score": answers.map_or(0.0, mean_applied),
        "search_event_id": event_id,
        "unanswered": unanswered,
    });
    let applied = if answers.is_some() {
        "labelled"
    } else {
        "none"
    };
    jev.decider
        .mark_items(
            asked,
            asked.composed(verdict),
            applied,
            &effects(event_id, shown, answers, jev.decider.applies()),
        )
        .await;
}

fn used_positions(shown: &[Shown<'_>], used: &[String]) -> Vec<usize> {
    shown
        .iter()
        .filter(|s| used.iter().any(|u| u == s.reference))
        .map(|s| s.position)
        .collect()
}

async fn label_used(jev: &SearchJev, asked: &Asked, answers: &[(usize, f64)], used: &[usize]) {
    for (position, p) in answers.iter().filter(|(at, _)| used.contains(at)) {
        let label = if is_relevant(*p) { "right" } else { "wrong" };
        jev.decider
            .outcome(
                asked,
                label,
                "search_used_reference",
                json!({ "position": position, "probability": p }),
            )
            .await;
    }
}

#[cfg(test)]
#[path = "search_decide_tests.rs"]
mod tests;
