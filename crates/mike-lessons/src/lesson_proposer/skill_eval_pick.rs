use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::live::{loads_before, short_name};
use super::numbers::{History, of_message};
use super::rounds::{self, Skill, Standing};
use super::trigger::{Choice, Offer};
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::likeness::{short_hash, with_numbers};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::this_answer::this_answer;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, SourceRef, Trace};
use crate::llm::decisions::{Answer, Question, record::DecisionSubject};
use crate::store::persistence::PersistError;

pub const POINT: &str = "skill_trigger";
pub const QUESTION_SET: &str = "skill_trigger_v2";
pub const NONE_KEY: &str = "none";
pub const CONSUMER: &str = "draft_skill_test";
pub const MIN_SKILL: f64 = 0.5;
const MESSAGE_CHARS: usize = 500;
const DESCRIPTION_CHARS: usize = 240;
const PROJECT_CHARS: usize = 400;
const DRAFTS_SQL: &str = "SELECT id FROM memory.skill_drafts
  WHERE id = $1 OR (folder = ANY($2) AND status <> 'rejected') ORDER BY id";

pub struct JevTrigger {
    decider: Decider,
    history: History,
    tripped: AtomicBool,
}

impl JevTrigger {
    pub fn new(env: Option<&DecisionEnv>) -> Option<Self> {
        Some(Self {
            decider: env?.decider(POINT)?,
            history: History::new(),
            tripped: AtomicBool::new(false),
        })
    }

    pub async fn open(env: Option<&DecisionEnv>) -> Option<Self> {
        let mut jev = Self::new(env)?;
        jev.history = loads_before(jev.decider.persist(), chrono::Utc::now()).await;
        Some(jev)
    }

    pub async fn made_from(
        &self,
        draft: i64,
        skills: &[Skill],
        listed_in: &[i64],
    ) -> Result<Vec<SourceRef>, PersistError> {
        let names: Vec<&str> = skills.iter().map(|(name, _)| short_name(name)).collect();
        let pool = self.decider.persist().pool();
        let drafts: Vec<i64> = crate::metrics::time_db("skill_drafts_offered", async move {
            sqlx::query_scalar(DRAFTS_SQL)
                .bind(draft)
                .bind(names)
                .fetch_all(pool)
                .await
        })
        .await?;
        let of = |kind: &'static str| {
            move |id: &i64| SourceRef {
                kind,
                id: id.to_string(),
                revision: None,
                happened_at: None,
                available_at: None,
            }
        };
        let requests = listed_in.iter().map(of("request"));
        Ok(drafts
            .iter()
            .map(of("skill_draft"))
            .chain(requests)
            .collect())
    }
}

pub fn destination(draft_id: i64) -> String {
    format!("skill_draft:{draft_id}")
}

pub fn question_key(number: usize) -> String {
    format!("message_{number}")
}

pub fn question(skills: &[Skill], number: usize) -> Question {
    let mut options: Vec<(&str, String)> = skills
        .iter()
        .map(|(name, description)| {
            (
                name.as_str(),
                head_chars(description.trim(), DESCRIPTION_CHARS),
            )
        })
        .collect();
    options.push((
        NONE_KEY,
        "no skill clearly matches the work; general knowledge is enough".to_owned(),
    ));
    let refs: Vec<(&str, &str)> = options.iter().map(|(k, v)| (*k, v.as_str())).collect();
    choice(
        &format!(
            "Which skill, if any, would you load before starting work on message {number}? A skill that only shares words with the message is not a match."
        ),
        &refs,
    )
}

pub fn shown_message(text: &str) -> String {
    head_chars(text.trim(), MESSAGE_CHARS)
}

pub fn state(project: &str, messages: &[&str]) -> Value {
    json!({
        "project": head_chars(project.trim(), PROJECT_CHARS),
        "messages": messages
            .iter()
            .zip(1_usize..)
            .map(|(text, number)| json!({ "number": number, "text": shown_message(text) }))
            .collect::<Vec<_>>(),
    })
}

pub fn loaded(asked: &Asked, key: &str) -> Option<String> {
    asked
        .choice(key)
        .filter(|(skill, p)| *skill != NONE_KEY && *p >= MIN_SKILL)
        .map(|(skill, _)| skill.to_owned())
}

fn effective(asked: &Asked, key: &str) -> Option<String> {
    asked.choice(key)?;
    Some(loaded(asked, key).unwrap_or_else(|| NONE_KEY.to_owned()))
}

pub fn effective_skill(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (key, _) = this_answer(answers, ask)?;
    effective(&Asked::answered(answers.clone()), key)
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: "message_*",
        version: 1,
        effective: effective_skill,
    }]
}

fn choices(standing: &Standing, count: usize) -> Option<Vec<Choice>> {
    (1..=count)
        .map(|number| {
            Some(Choice {
                message: i64::try_from(number).ok()?,
                load: standing
                    .chosen(number)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

fn mean_score(asked: &Asked) -> f64 {
    let scores: Vec<f64> = asked
        .answers
        .keys()
        .filter_map(|key| asked.choice(key))
        .map(|(_, p)| p)
        .collect();
    if scores.is_empty() {
        return 0.0;
    }
    scores.iter().sum::<f64>() / scores.len() as f64
}

pub struct Picked {
    pub choices: Vec<Choice>,
    pub record_id: Option<i64>,
}

pub async fn label_against_expected(
    jev: &JevTrigger,
    record_id: Option<i64>,
    correct: (usize, usize),
) {
    let Some(id) = record_id else {
        return;
    };
    let (right, total) = correct;
    let label = if right * 4 >= total * 3 {
        "right"
    } else {
        "wrong"
    };
    crate::llm::decisions::point::record_outcome(
        jev.decider.persist(),
        id,
        label,
        "expected_trigger",
        json!({ "correct": right, "queries": total }),
    )
    .await;
}

type Offered = BTreeMap<usize, Vec<Skill>>;

fn applied_mark(asked: &Asked, applies: bool) -> &'static str {
    let picks_any = asked.answers.keys().any(|key| loaded(asked, key).is_some());
    if applies && picks_any && !asked.failed() {
        "chosen"
    } else {
        "none"
    }
}

fn effects(
    asked: &Asked,
    offered: &Offered,
    draft_id: Option<i64>,
    applies: bool,
) -> Vec<ItemEffect> {
    let counted = applies && !asked.failed();
    offered
        .keys()
        .map(|number| {
            let key = question_key(*number);
            let answer = effective(asked, &key).map(|skill| json!(skill));
            let action = match answer {
                Some(_) if counted => "counted_in_the_draft_test",
                _ => "none",
            };
            let mut effect = ItemEffect::new(key, CONSUMER, action);
            effect.effective = answer;
            effect.destination = draft_id.filter(|_| action != "none").map(destination);
            effect
        })
        .collect()
}

struct Asking<'a> {
    jev: &'a JevTrigger,
    offer: &'a Offer<'a>,
    messages: &'a [&'a str],
    rounds: usize,
}

impl Asking<'_> {
    fn draft(&self) -> String {
        let described = self
            .offer
            .entries
            .iter()
            .find(|(name, _)| name == self.offer.name)
            .map_or("", |(_, description)| description.as_str());
        format!("{}@{}", self.offer.name, short_hash(described))
    }

    fn numbers(&self, offered: &Offered) -> Vec<(String, Value)> {
        offered
            .iter()
            .filter_map(|(number, skills)| {
                let text = shown_message(self.messages.get(number - 1)?);
                let numbers = of_message(&text, skills, &self.jev.history);
                Some((question_key(*number), numbers))
            })
            .collect()
    }

    fn subject(&self, round: usize, offered: &Offered) -> DecisionSubject {
        let draft = format!("draft:{}", self.draft());
        let items = offered
            .keys()
            .filter_map(|number| {
                let message = short_hash(self.messages.get(number - 1)?);
                let item = ItemTrace::of(format!("{draft}/said:{message}/round:{round}"));
                Some((question_key(*number), item))
            })
            .collect();
        DecisionSubject {
            trace: Trace {
                group_key: Some(draft),
                trigger: Some("draft_evaluation"),
                feature_version: Some("skill_numbers_1".to_owned()),
                items,
                sources: self.offer.made_from.to_vec(),
                ..Trace::default()
            },
            ..DecisionSubject::default()
        }
    }

    async fn put(&self, round: usize, offered: Offered) -> Option<Asked> {
        let state = with_numbers(
            state(self.offer.project, self.messages),
            self.numbers(&offered),
        );
        let questions = offered
            .iter()
            .map(|(number, skills)| (question_key(*number), question(skills, *number)))
            .collect();
        let decider = &self.jev.decider;
        let about = json!({
            "min_skill": MIN_SKILL,
            "draft": self.draft(),
            "skills": self.offer.entries.len(),
            "round": round,
            "rounds": self.rounds,
        });
        let asked = decider
            .ask(
                QUESTION_SET,
                state,
                questions,
                self.subject(round, &offered),
                about,
            )
            .await;
        if asked.failed() {
            self.jev.tripped.store(true, Ordering::Relaxed);
        }
        let applies = decider.applies();
        decider
            .mark_items(
                &asked,
                asked.composed(json!({ "score": mean_score(&asked) })),
                applied_mark(&asked, applies),
                &effects(&asked, &offered, self.offer.draft_id, applies),
            )
            .await;
        (!asked.failed()).then_some(asked)
    }
}

pub async fn ask_batch(jev: &JevTrigger, offer: &Offer<'_>, messages: &[&str]) -> Option<Picked> {
    if jev.tripped.load(Ordering::Relaxed) {
        return None;
    }
    let rounds = rounds::split(offer.entries);
    let asking = Asking {
        jev,
        offer,
        messages,
        rounds: rounds.len(),
    };
    let mut standing = Standing::default();
    let mut record_id = None;
    for (round, skills) in rounds.iter().enumerate() {
        let offered = (1..=messages.len())
            .map(|number| (number, skills.clone()))
            .collect();
        let asked = asking.put(round + 1, offered).await?;
        standing.add(&asked, 1..=messages.len());
        record_id = asked.record_id.filter(|_| rounds.len() == 1);
    }
    let undecided = standing.undecided();
    if !undecided.is_empty() {
        let offered = undecided
            .iter()
            .map(|(number, names)| (*number, rounds::only(offer.entries, names)))
            .collect();
        let last = asking.put(rounds.len() + 1, offered).await?;
        standing.settle(&last);
    }
    choices(&standing, messages.len())
        .filter(|_| jev.decider.applies())
        .map(|choices| Picked { choices, record_id })
}

#[cfg(test)]
#[path = "skill_eval_pick_tests.rs"]
mod tests;
