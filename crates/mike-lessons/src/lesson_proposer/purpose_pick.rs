use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use serde_json::{Value, json};

use super::heard::FAILURES_BEFORE_STOP;
use super::purpose::{
    Known, SAME_NAME, by_the_words, plan_moves as plan_moves_by_words, same_purpose,
    sorted_by_project,
};
use super::topic_pairs::{Same, Samples, candidates_for, items, may_merge, merge, same_name};
use crate::lesson_evidence::asking::{NOTHING_DONE, about, with_features};
use crate::lesson_evidence::keys;
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::remembered::Answerer;
use crate::llm::decisions::trace::{ByRule, ItemEffect};
use crate::llm::decisions::{Answer, Question, record::DecisionSubject};
use crate::store::persistence::lessons::placement::SkillPurpose;
use crate::store::persistence::lessons::topic_merges::PlannedMerge;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "topic_merge";
pub const QUESTION_SET: &str = "topic_merge_v3";
pub const MIN_SAME: f64 = 0.7;
pub const MIN_SURE: f64 = 0.9;
const CONSUMER: &str = "topic_merges";
const MAX_CALLS: usize = 12;
const REMEMBER_FOR: Duration = Duration::from_secs(24 * 60 * 60);
const REUSE_WITHIN: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const SAMPLE_LESSONS: usize = 3;
const SAMPLE_CHARS: usize = 120;

struct Verdict {
    at: Instant,
    by: Answerer,
    same: Option<Same>,
}

static VERDICTS: LazyLock<DashMap<String, Verdict>> = LazyLock::new(DashMap::new);

fn verdict_key(topic: &SkillPurpose, candidates: &[&SkillPurpose]) -> String {
    let names: Vec<&str> = candidates.iter().map(|c| c.topic.as_str()).collect();
    format!(
        "{}\u{1f}{}\u{1f}{}",
        topic.project_id,
        topic.topic,
        names.join("\u{1f}")
    )
}

fn remembered(by: &Answerer, key: &str, now: Instant) -> Option<Option<Same>> {
    VERDICTS
        .get(key)
        .filter(|kept| kept.by == *by && now.duration_since(kept.at) < REMEMBER_FOR)
        .map(|kept| kept.same.clone())
}

fn remember(by: &Answerer, key: String, same: Option<Same>, now: Instant) {
    let by = by.clone();
    VERDICTS.insert(key, Verdict { at: now, by, same });
}

pub fn applied_for(verdict: Option<Option<(usize, f64)>>) -> &'static str {
    match verdict {
        Some(Some(_)) => "chosen",
        Some(None) => "skipped",
        None => "none",
    }
}

pub fn question_key(index: usize) -> String {
    format!("candidate_{index}")
}

pub fn questions(count: usize) -> BTreeMap<String, Question> {
    (0..count)
        .map(|index| {
            (
                question_key(index),
                noul(
                    &format!(
                        "Do `topic.sample_lessons` and `candidates[{index}].sample_lessons` describe the same area of work?"
                    ),
                    "both sets of lessons describe the same area of work",
                    "the sets of lessons describe different areas of work",
                ),
            )
        })
        .collect()
}

pub fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    head_chars(line.unwrap_or_default(), SAMPLE_CHARS)
}

fn card(purpose: &SkillPurpose, samples: &Samples) -> Value {
    let sample = samples.get(&(purpose.project_id, purpose.topic.clone()));
    json!({
        "topic": purpose.topic,
        "sample_lessons": sample.map(Vec::as_slice).unwrap_or_default(),
    })
}

pub fn state(topic: &SkillPurpose, candidates: &[&SkillPurpose], samples: &Samples) -> Value {
    json!({
        "topic": card(topic, samples),
        "candidates": candidates.iter().map(|c| card(c, samples)).collect::<Vec<_>>(),
    })
}

async fn load_samples(
    decider: &Decider,
    samples: &mut Samples,
    topic: &SkillPurpose,
    candidates: &[&SkillPurpose],
) {
    for purpose in std::iter::once(topic).chain(candidates.iter().copied()) {
        let key = (purpose.project_id, purpose.topic.clone());
        if samples.contains_key(&key) {
            continue;
        }
        let lines = match decider
            .persist()
            .lessons()
            .list_lessons_by_topic(purpose.project_id, &purpose.topic)
            .await
        {
            Ok(rows) => rows
                .iter()
                .take(SAMPLE_LESSONS)
                .map(|row| first_line(&row.text))
                .collect(),
            Err(error) => {
                tracing::warn!(%error, topic = %purpose.topic, "topic_merge: lesson samples unavailable");
                Vec::new()
            }
        };
        samples.insert(key, lines);
    }
}

pub fn compose(asked: &Asked, count: usize) -> Option<Option<(usize, f64)>> {
    if asked.failed() {
        return None;
    }
    let best = (0..count)
        .filter_map(|index| Some((index, asked.noul(&question_key(index))?)))
        .filter(|(_, p)| *p >= MIN_SAME)
        .max_by(|a, b| a.1.total_cmp(&b.1));
    Some(best)
}

struct Pass<'d> {
    decider: &'d Decider,
    known: &'d Known,
    answers_left: usize,
    failures_in_a_row: usize,
    samples: Samples,
}

impl Pass<'_> {
    fn may_ask(&self) -> bool {
        self.answers_left > 0 && self.failures_in_a_row < FAILURES_BEFORE_STOP
    }

    fn heard(&mut self, answered: bool) {
        if answered {
            self.answers_left -= 1;
            self.failures_in_a_row = 0;
        } else {
            self.failures_in_a_row += 1;
        }
    }
}

async fn waits_after_unusable_answers(decider: &Decider, state: &Value) -> bool {
    match decider
        .persist()
        .lessons()
        .unusable_answers_to(POINT, state)
        .await
    {
        Ok(found) => found.waits,
        Err(error) => {
            tracing::warn!(%error, "topic_merge: earlier unusable answers could not be read");
            false
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pair {
    key: String,
    may_merge: bool,
}

struct Ready<'a> {
    facts: Value,
    asked: BTreeMap<String, Question>,
    subject: DecisionSubject,
    candidates: Vec<&'a SkillPurpose>,
    pairs: Vec<Pair>,
}

impl Pass<'_> {
    async fn ready<'a>(
        &mut self,
        topic: &SkillPurpose,
        candidates: Vec<&'a SkillPurpose>,
    ) -> Ready<'a> {
        load_samples(self.decider, &mut self.samples, topic, &candidates).await;
        let items = items(self.known, (topic, &self.samples), &candidates);
        let subject = DecisionSubject {
            project_id: Some(topic.project_id),
            ..DecisionSubject::default()
        };
        let key = format!("topic:{}/{}", topic.project_id, topic.topic);
        Ready {
            facts: with_features(state(topic, &candidates, &self.samples), &items),
            asked: questions(candidates.len()),
            subject: about(subject, Some(key), &items, Vec::new()),
            pairs: candidates
                .iter()
                .map(|c| Pair {
                    key: keys::topics(topic.project_id, &topic.topic, &c.topic),
                    may_merge: may_merge(topic, c),
                })
                .collect(),
            candidates,
        }
    }

    async fn by_rule<'a>(
        &mut self,
        topic: &SkillPurpose,
        twin: &'a SkillPurpose,
    ) -> (&'a SkillPurpose, Same) {
        let ready = self.ready(topic, vec![twin]).await;
        let answers = BTreeMap::from([(
            question_key(0),
            Answer::Noul {
                noul: 1.0,
                confidence: Some(1.0),
            },
        )]);
        let rule = ByRule {
            rule: SAME_NAME,
            answers,
        };
        let asked = self.decider.settled_by_rule(
            QUESTION_SET,
            &ready.facts,
            &ready.asked,
            &ready.subject,
            rule,
        );
        let same = Same {
            topic: twin.topic.clone(),
            probability: 1.0,
            attempt_id: asked.attempt_id,
        };
        mark(self.decider, &asked, &ready.pairs, Some(Some((0, 1.0)))).await;
        (twin, same)
    }
}

async fn survivor_for<'a>(
    pass: &mut Pass<'_>,
    survivors: &[&'a SkillPurpose],
    topic: &SkillPurpose,
) -> Option<PlannedMerge> {
    let (decider, known) = (pass.decider, pass.known);
    let candidates: Vec<&'a SkillPurpose> = candidates_for(known, survivors, topic);
    if candidates.is_empty() {
        return None;
    }
    let without_answer = || {
        candidates
            .iter()
            .find(|s| !decider.applies() && same_purpose(&s.topic, &topic.topic))
            .map(|s| by_the_words(&topic.topic, &s.topic))
    };
    let planned = |found: Option<Same>| {
        let same = found?;
        let survivor = candidates.iter().find(|c| c.topic == same.topic)?;
        Some(merge(known, topic, survivor, &same))
    };
    let key = verdict_key(topic, &candidates);
    let by = decider.answerer(QUESTION_SET);
    if decider.applies() {
        if let Some(found) = remembered(&by, &key, Instant::now()) {
            return planned(found);
        }
        if let Some(twin) = candidates.iter().copied().find(|c| same_name(c, topic)) {
            let (survivor, same) = pass.by_rule(topic, twin).await;
            return Some(merge(known, topic, survivor, &same));
        }
    }
    let ready = pass.ready(topic, candidates.clone()).await;
    if decider.applies()
        && let Some(found) = reused(decider, &ready).await
    {
        remember(&by, key, found.clone(), Instant::now());
        return planned(found);
    }
    let plain = state(topic, &candidates, &pass.samples);
    if !pass.may_ask() || waits_after_unusable_answers(decider, &plain).await {
        return without_answer();
    }
    let verdict = ask_verdict(decider, ready).await;
    pass.heard(verdict.is_some());
    match verdict {
        Some(found) if decider.applies() => {
            remember(&by, key, found.clone(), Instant::now());
            planned(found)
        }
        _ => without_answer(),
    }
}

fn same_as(
    asked: &Asked,
    found: Option<(usize, f64)>,
    candidates: &[&SkillPurpose],
) -> Option<Same> {
    let (index, probability) = found?;
    Some(Same {
        topic: candidates.get(index)?.topic.clone(),
        probability,
        attempt_id: asked.attempt_id,
    })
}

async fn reused(decider: &Decider, ready: &Ready<'_>) -> Option<Option<Same>> {
    let asked = decider
        .reuse(
            QUESTION_SET,
            &ready.facts,
            &ready.asked,
            &ready.subject,
            REUSE_WITHIN,
        )
        .await?;
    let found = compose(&asked, ready.candidates.len())?;
    Some(same_as(&asked, found, &ready.candidates))
}

fn taken_as_same(asked: &Asked, index: usize, chosen: bool) -> Option<bool> {
    let p = asked.noul(&question_key(index))?;
    if chosen {
        Some(true)
    } else {
        (p < MIN_SAME).then_some(false)
    }
}

pub fn effective(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let this = ask.get(THIS_QUESTION)?.as_str()?;
    let index = (0..answers.len()).find(|index| question_key(*index) == this)?;
    let asked = Asked::answered(answers.clone());
    let chosen = compose(&asked, answers.len())?.is_some_and(|(best, _)| best == index);
    taken_as_same(&asked, index, chosen).map(|same| same.to_string())
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: "candidate_*",
        version: 1,
        effective,
    }]
}

fn effects(
    asked: &Asked,
    pairs: &[Pair],
    verdict: Option<Option<(usize, f64)>>,
    in_force: bool,
) -> Vec<ItemEffect> {
    let Some(found) = verdict else {
        return Vec::new();
    };
    pairs
        .iter()
        .enumerate()
        .map(|(index, pair)| {
            let action = match found {
                Some((best, p)) if best == index && p >= MIN_SURE && pair.may_merge => "merged",
                Some((best, _)) if best == index => "suggested",
                _ => NOTHING_DONE,
            };
            let action = if in_force { action } else { NOTHING_DONE };
            let chosen = found.is_some_and(|(best, _)| best == index);
            let mut effect = ItemEffect::new(question_key(index), CONSUMER, action);
            effect.effective = in_force
                .then(|| taken_as_same(asked, index, chosen))
                .flatten()
                .map(Value::from);
            effect.destination = Some(pair.key.clone());
            effect
        })
        .collect()
}

async fn mark(
    decider: &Decider,
    asked: &Asked,
    pairs: &[Pair],
    verdict: Option<Option<(usize, f64)>>,
) {
    let score = match verdict {
        Some(Some((_, p))) => p,
        Some(None) => 1.0 - max_noul(asked, pairs.len()),
        None => 0.0,
    };
    decider
        .mark_items(
            asked,
            asked.composed(json!({ "score": score })),
            applied_for(verdict),
            &effects(asked, pairs, verdict, decider.applies()),
        )
        .await;
}

async fn ask_verdict(decider: &Decider, ready: Ready<'_>) -> Option<Option<Same>> {
    let asked = decider
        .ask(
            QUESTION_SET,
            ready.facts,
            ready.asked,
            ready.subject,
            json!({ "min_same": MIN_SAME, "min_sure": MIN_SURE }),
        )
        .await;
    let verdict = compose(&asked, ready.candidates.len());
    mark(decider, &asked, &ready.pairs, verdict).await;
    verdict.map(|found| same_as(&asked, found, &ready.candidates))
}

fn max_noul(asked: &Asked, count: usize) -> f64 {
    (0..count)
        .filter_map(|index| asked.noul(&question_key(index)))
        .fold(0.0, f64::max)
}

pub async fn plan_moves(
    env: Option<&DecisionEnv>,
    purposes: &[SkillPurpose],
    known: &Known,
) -> BTreeMap<i64, Vec<PlannedMerge>> {
    let Some(decider) = env.and_then(|e| e.decider(POINT)) else {
        return plan_moves_by_words(purposes, &known.apart);
    };
    let mut pass = Pass {
        decider: &decider,
        known,
        answers_left: MAX_CALLS,
        failures_in_a_row: 0,
        samples: Samples::new(),
    };
    let mut plan = BTreeMap::new();
    for (project_id, topics) in sorted_by_project(purposes) {
        let mut survivors: Vec<&SkillPurpose> = Vec::new();
        let mut moves = Vec::new();
        for topic in topics {
            let planned = survivor_for(&mut pass, &survivors, topic).await;
            if planned.as_ref().is_none_or(|merge| !merge.sure) {
                survivors.push(topic);
            }
            moves.extend(planned);
        }
        if !moves.is_empty() {
            plan.insert(project_id, moves);
        }
    }
    plan
}

#[cfg(test)]
#[path = "purpose_pick_tests.rs"]
mod tests;
