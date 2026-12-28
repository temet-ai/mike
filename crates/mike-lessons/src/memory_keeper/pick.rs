use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::pick_examples::ask_key;
use super::pick_named::{Named, named};
use super::pick_numbers::{of_any, of_the_choice, ties};
use super::pick_outcome::Outcome;
use super::resolve::{Pick, Resolution, ResolveInput, ThreadFacts, ranked_candidates};
use super::said::said;
use super::snapshot::ProjectThreads;
use crate::llm::decisions::env::{DecisionEnv, head_chars, tail_chars};
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::llm::decisions::point::{Asked, Decider, choice, noul};
use crate::llm::decisions::trace::{ByRule, ItemTrace, LeftOut, NotAsked, SourceRef, Trace};
use crate::llm::decisions::{Answer, Question, record::DecisionSubject};

pub const POINT: &str = "thread_pick";
pub const QUESTION_SET: &str = "thread_pick_v3";
pub const NONE_KEY: &str = "none";
pub const MIN_PICK: f64 = 0.5;
pub const ABOUT_AT: f64 = 0.7;
pub const QUESTION: &str = "thread";
pub const ABOUT: &str = "about_a_candidate_thread";
const MAX_CANDIDATES: usize = 6;
const MOST_LEFT_OUT: usize = 10;
const PROMPT_CHARS: usize = 600;
const TURN_CHARS: usize = 300;
const LABEL_CHARS: usize = 160;
const SECONDS_PER_DAY: f64 = 86_400.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub resolution: Resolution,
    pub score: f64,
    pub applied: &'static str,
}

#[derive(Default)]
pub struct Decided {
    pub resolution: Option<Resolution>,
    pub outcome: Option<Outcome>,
}

fn label(thread: Option<&ThreadFacts>, slug: &str) -> String {
    match thread {
        Some(t) => head_chars(&format!("{}: {}", t.title, t.goal), LABEL_CHARS),
        None => slug.to_owned(),
    }
}

pub fn questions(candidates: &[Pick], threads: &[ThreadFacts]) -> BTreeMap<String, Question> {
    let mut options: Vec<(String, String)> = candidates
        .iter()
        .map(|pick| {
            let thread = threads.iter().find(|t| t.slug == pick.slug);
            (pick.slug.clone(), label(thread, &pick.slug))
        })
        .collect();
    options.push((
        NONE_KEY.to_owned(),
        "the message continues none of these threads: a new topic, a general question or unrelated work"
            .to_owned(),
    ));
    let refs: Vec<(&str, &str)> = options
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    BTreeMap::from([
        (
            QUESTION.to_owned(),
            choice(
                "Which thread's work does `operator_message` continue?",
                &refs,
            ),
        ),
        (
            ABOUT.to_owned(),
            noul(
                "Is `operator_message` about the work of any thread in `candidate_threads`?",
                "The message is about the work of one of the candidate threads.",
                "The message shares at most a word with the candidate threads, asks a general question or starts unrelated work.",
            ),
        ),
    ])
}

fn days_since(thread: Option<&ThreadFacts>, now: DateTime<Utc>) -> Option<f64> {
    let seconds = now
        .signed_duration_since(thread?.last_checkpoint_at)
        .num_seconds()
        .max(0);
    Some((seconds as f64 / SECONDS_PER_DAY * 10.0).round() / 10.0)
}

pub fn state(input: &ResolveInput<'_>, message: &str, candidates: &[Pick]) -> Value {
    let turns: Vec<String> = input
        .session
        .recent_turn_text
        .iter()
        .rev()
        .filter_map(|turn| typed_by_operator(turn))
        .take(3)
        .map(|turn| tail_chars(&turn, TURN_CHARS))
        .collect();
    let cards: Vec<Value> = candidates
        .iter()
        .map(|pick| {
            let thread = input.threads.iter().find(|t| t.slug == pick.slug);
            json!({
                "slug": pick.slug,
                "title": thread.map(|t| t.title.as_str()),
                "goal": thread.map(|t| tail_chars(&t.goal, LABEL_CHARS)),
                "status": thread.map(|t| t.status.as_str()),
                "days_since_checkpoint": days_since(thread, input.now),
            })
        })
        .collect();
    json!({
        "operator_message": tail_chars(message, PROMPT_CHARS),
        "recent_turns_newest_first": turns,
        "candidate_threads": cards,
    })
}

pub fn compose(asked: &Asked, candidates: &[Pick]) -> Option<Picked> {
    if asked.failed() {
        return None;
    }
    let about = asked.noul(ABOUT)?;
    if !is_about(about) {
        return Some(Picked {
            resolution: Resolution::None,
            score: 1.0 - about,
            applied: "skipped",
        });
    }
    let (key, probability) = asked.choice(QUESTION)?;
    if key == NONE_KEY {
        return Some(Picked {
            resolution: Resolution::None,
            score: probability,
            applied: "skipped",
        });
    }
    let pick = candidates.iter().find(|p| p.slug == key)?;
    if probability < MIN_PICK {
        return Some(Picked {
            resolution: Resolution::None,
            score: 1.0 - probability,
            applied: "skipped",
        });
    }
    Some(Picked {
        resolution: Resolution::One(pick.clone()),
        score: probability,
        applied: "chosen",
    })
}

fn offered_in(state: &Value) -> Vec<Pick> {
    state["candidate_threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|card| card["slug"].as_str())
        .map(|slug| Pick {
            slug: slug.to_owned(),
            score: 0.0,
            signals: Vec::new(),
        })
        .collect()
}

pub fn effective_thread(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let candidates = offered_in(&ask["state"]);
    let picked = compose(&Asked::answered(answers.clone()), &candidates)?;
    Some(match picked.resolution {
        Resolution::One(pick) => pick.slug,
        Resolution::Several(_) | Resolution::None => NONE_KEY.to_owned(),
    })
}

pub fn effective_about(answers: &BTreeMap<String, Answer>, _: &Value) -> Option<String> {
    let about = answers.get(ABOUT).and_then(Answer::noul)?;
    Some(is_about(about).to_string())
}

pub fn is_about(probability: f64) -> bool {
    probability >= ABOUT_AT
}

pub fn composers() -> Vec<Composer> {
    vec![
        Composer {
            point: POINT,
            axis: QUESTION,
            version: 1,
            effective: effective_thread,
        },
        Composer {
            point: POINT,
            axis: ABOUT,
            version: 1,
            effective: effective_about,
        },
    ]
}

fn threads_shown(project: &ProjectThreads, candidates: &[Pick]) -> Vec<SourceRef> {
    candidates
        .iter()
        .filter_map(|pick| project.entry(&pick.slug))
        .map(|entry| SourceRef {
            kind: "thread",
            id: entry.thread_id.to_string(),
            revision: None,
            happened_at: None,
            available_at: None,
        })
        .collect()
}

struct Choosing<'a, 'i> {
    decider: &'a Decider,
    project: &'a ProjectThreads,
    input: &'a ResolveInput<'i>,
    message: &'a str,
}

impl Choosing<'_, '_> {
    fn facts(&self, candidates: &[Pick]) -> Value {
        let facts = state(self.input, self.message, candidates);
        let ties = ties(candidates);
        let numbers = vec![
            (QUESTION.to_owned(), of_the_choice(&facts, &ties)),
            (ABOUT.to_owned(), of_any(&facts, &ties)),
        ];
        with_numbers(facts, numbers)
    }

    fn subject(&self, facts: &Value, shown: &[Pick], left_out: &[Pick]) -> DecisionSubject {
        let session = self.input.session.session_uuid;
        let left_out = left_out
            .iter()
            .take(MOST_LEFT_OUT)
            .map(|pick| LeftOut {
                question_key: QUESTION.to_owned(),
                item: ItemTrace::of(format!("{}/{}", ask_key(session, facts), pick.slug)),
                by: "after_the_first_six",
                score: Some(pick.score),
            })
            .collect();
        DecisionSubject {
            session_id: self.decider.persist().id_cache.session(&session),
            trace: Trace {
                subject_key: Some(ask_key(session, facts)),
                trigger: Some("prompt"),
                known_until: Some(self.input.now),
                feature_version: Some("thread_numbers_1".to_owned()),
                left_out,
                sources: threads_shown(self.project, shown),
                ..Trace::default()
            },
            ..DecisionSubject::default()
        }
    }

    fn by_rule(&self, resolution: Resolution, rule: &'static str) -> Decided {
        let candidates = match &resolution {
            Resolution::One(pick) => vec![pick.clone()],
            Resolution::Several(_) | Resolution::None => {
                ranked_candidates(self.input, MAX_CANDIDATES)
            }
        };
        let right = match &resolution {
            Resolution::One(pick) => pick.slug.clone(),
            Resolution::Several(_) | Resolution::None => NONE_KEY.to_owned(),
        };
        let facts = self.facts(&candidates);
        let about = if right == NONE_KEY { 0.0 } else { 1.0 };
        let asked = self.decider.settled_by_rule(
            QUESTION_SET,
            &facts,
            &questions(&candidates, self.input.threads),
            &self.subject(&facts, &candidates, &[]),
            ByRule {
                rule,
                answers: BTreeMap::from([
                    (
                        QUESTION.to_owned(),
                        Answer::Choice {
                            probabilities: BTreeMap::from([(right.clone(), 1.0)]),
                            choice: right,
                            confidence: Some(1.0),
                        },
                    ),
                    (
                        ABOUT.to_owned(),
                        Answer::Noul {
                            noul: about,
                            confidence: Some(1.0),
                        },
                    ),
                ]),
            },
        );
        let picked = Picked {
            applied: if about > 0.0 { "chosen" } else { "skipped" },
            resolution,
            score: 1.0,
        };
        self.decided(asked, Some(picked))
    }

    async fn by_asking(&self) -> Option<Decided> {
        let ranked = ranked_candidates(self.input, usize::MAX);
        let (candidates, left_out) = ranked.split_at(ranked.len().min(MAX_CANDIDATES));
        let facts = self.facts(candidates);
        let subject = self.subject(&facts, candidates, left_out);
        if candidates.is_empty() {
            let why = NotAsked::NoCandidates("no open thread has anything to do with the session");
            self.decider.not_asked(QUESTION_SET, &facts, &subject, why);
            return None;
        }
        let asked = self
            .decider
            .ask(
                QUESTION_SET,
                facts,
                questions(candidates, self.input.threads),
                subject,
                json!({ "min_pick": MIN_PICK, "max_candidates": MAX_CANDIDATES }),
            )
            .await;
        let picked = compose(&asked, candidates);
        Some(self.decided(asked, picked))
    }

    fn decided(&self, asked: Asked, picked: Option<Picked>) -> Decided {
        let composed = asked.composed(json!({ "score": picked.as_ref().map_or(0.0, |p| p.score) }));
        let applied = picked.as_ref().map_or("none", |p| p.applied);
        Decided {
            resolution: picked
                .filter(|_| self.decider.applies())
                .map(|picked| picked.resolution),
            outcome: Some(Outcome {
                decider: self.decider.clone(),
                asked,
                composed,
                applied,
            }),
        }
    }
}

pub fn by_name(
    input: &ResolveInput<'_>,
    closed: &[String],
    message: &str,
) -> Option<(Resolution, &'static str)> {
    match named(message, input.threads, closed) {
        Named::Open(slug) => ranked_candidates(input, usize::MAX)
            .into_iter()
            .find(|pick| pick.slug == slug)
            .map(|pick| (Resolution::One(pick), "open_thread_named")),
        Named::Closed(_) => Some((Resolution::None, "closed_thread_named")),
        Named::Unclear => None,
    }
}

pub async fn decide(
    env: Option<&DecisionEnv>,
    input: &ResolveInput<'_>,
    project: &ProjectThreads,
) -> Decided {
    let Some(decider) = env.and_then(|e| e.decider(POINT)).map(Decider::inline) else {
        return Decided::default();
    };
    let message = input.prompt.map(said).unwrap_or_default().typed;
    if message.is_empty() {
        return Decided::default();
    }
    let choosing = Choosing {
        decider: &decider,
        project,
        input,
        message: &message,
    };
    match by_name(input, &project.closed, &message) {
        Some((resolution, rule)) => choosing.by_rule(resolution, rule),
        None => choosing.by_asking().await.unwrap_or_default(),
    }
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
