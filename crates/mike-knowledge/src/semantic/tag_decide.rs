use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::{Value, json};

use super::pattern_examples::corrected_answers;
use super::pattern_numbers::of_correction;
use super::tagger::AnchorHit;
use super::unanswered::Unanswered;
use crate::llm::decisions::env::{head_chars, tail_chars};
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::this_answer::this_answer;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, SourceRef, Trace};
use crate::llm::decisions::{Answer, Question, record::DecisionSubject};
use crate::search_events::sources::source;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::semantic::{CorrectionForTagging, ItemText, NewAssignment};

pub const POINT: &str = "semantic_tag";
pub const QUESTION_SET: &str = "semantic_tag_v2";
pub const CONSUMER: &str = "pattern_index";
pub const NONE_KEY: &str = "none";
pub const MIN_PATTERN: f64 = 0.5;
const GROUP: usize = 6;
const MAX_CALLS: usize = 8;
const ALONE_AFTER: i64 = 3;
const TEXT_CHARS: usize = 500;
const DEFINITION_EXAMPLES: usize = 2;
const DEFINITION_CHARS: usize = 200;
const DONE_CHARS: usize = 240;

type Decided = (i64, Option<String>, f64);

pub struct Unit<'a> {
    pub correction: &'a CorrectionForTagging,
    pub text: String,
    pub done: String,
    pub anchors: Vec<(AnchorHit, String)>,
}

pub fn question_key(item_id: i64) -> String {
    format!("correction_{item_id}")
}

pub fn patterns(unit: &Unit<'_>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for (anchor, _) in &unit.anchors {
        if !anchor.pattern.is_empty() && !seen.contains(&anchor.pattern) {
            seen.push(anchor.pattern.clone());
        }
    }
    seen
}

fn definition(unit: &Unit<'_>, pattern: &str) -> String {
    let examples: Vec<String> = unit
        .anchors
        .iter()
        .filter(|(anchor, text)| anchor.pattern == pattern && !text.trim().is_empty())
        .take(DEFINITION_EXAMPLES)
        .map(|(_, text)| format!("\"{}\"", tail_chars(text.trim(), DEFINITION_CHARS)))
        .collect();
    if examples.is_empty() {
        return format!("The operator corrects the same kind of mistake as the {pattern} pattern.");
    }
    format!(
        "The operator corrects the same kind of mistake as the {pattern} pattern, defined by these corrections: {}",
        examples.join(" | ")
    )
}

pub fn questions(group: &[Unit<'_>]) -> BTreeMap<String, Question> {
    group
        .iter()
        .map(|unit| {
            let mut options: Vec<(String, String)> = patterns(unit)
                .into_iter()
                .map(|p| {
                    let meaning = definition(unit, &p);
                    (p, meaning)
                })
                .collect();
            options.push((
                NONE_KEY.to_owned(),
                "none of these patterns matches the correction".to_owned(),
            ));
            let refs: Vec<(&str, &str)> = options
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            (
                question_key(unit.correction.item_id),
                choice(
                    &format!(
                        "Which correction pattern does correction {} match? Choose a pattern only when the operator is correcting the same kind of mistake as its examples.",
                        unit.correction.item_id
                    ),
                    &refs,
                ),
            )
        })
        .collect()
}

pub fn state(group: &[Unit<'_>]) -> Value {
    json!({
        "corrections": group
            .iter()
            .map(|unit| json!({
                "correction_item_id": unit.correction.item_id,
                "text": head_chars(&unit.text, TEXT_CHARS),
                "what_the_assistant_had_done": tail_chars(unit.done.trim(), DONE_CHARS),
                "pattern_examples": unit.anchors.iter().map(|(a, text)| json!({
                    "pattern": a.pattern,
                    "similarity": (a.similarity * 1000.0).round() / 1000.0,
                    "text": tail_chars(text, TEXT_CHARS),
                })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    })
}

fn tag_of(asked: &Asked, key: &str) -> Option<(Option<String>, f64)> {
    let (pattern, p) = asked.choice(key)?;
    let is_tag = pattern != NONE_KEY && p >= MIN_PATTERN;
    Some((is_tag.then(|| pattern.to_owned()), p))
}

pub fn effective_tag(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (key, _) = this_answer(answers, ask)?;
    let (tag, _) = tag_of(&Asked::answered(answers.clone()), key)?;
    Some(tag.unwrap_or_else(|| NONE_KEY.to_owned()))
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: "correction_*",
        version: 1,
        effective: effective_tag,
    }]
}

pub fn compose(asked: &Asked, group: &[Unit<'_>]) -> Vec<Decided> {
    group
        .iter()
        .filter_map(|unit| {
            let id = unit.correction.item_id;
            let (tag, p) = tag_of(asked, &question_key(id))?;
            let is_known = tag.as_ref().is_none_or(|tag| patterns(unit).contains(tag));
            is_known.then_some((id, tag, p))
        })
        .collect()
}

fn apply(rows: &mut [NewAssignment], group: &[Unit<'_>], decided: &[Decided]) {
    for (id, pattern, _) in decided {
        let Some(row) = rows.iter_mut().find(|r| r.correction_item_id == *id) else {
            continue;
        };
        let anchor = group
            .iter()
            .find(|u| u.correction.item_id == *id)
            .and_then(|u| {
                u.anchors
                    .iter()
                    .find(|(a, _)| Some(&a.pattern) == pattern.as_ref())
                    .map(|(a, _)| a.item_id)
            });
        row.pattern.clone_from(pattern);
        if anchor.is_some() {
            row.anchor_item_id = anchor;
        }
    }
}

fn mean(decided: &[Decided]) -> f64 {
    if decided.is_empty() {
        return 0.0;
    }
    decided.iter().map(|(_, _, p)| p).sum::<f64>() / decided.len() as f64
}

#[derive(Default)]
struct Said {
    texts: HashMap<i64, ItemText>,
    done: HashMap<i64, String>,
}

impl Said {
    fn text(&self, item: i64) -> String {
        self.texts
            .get(&item)
            .map(|said| said.text.clone())
            .unwrap_or_default()
    }

    fn done(&self, turn: i64) -> String {
        self.done.get(&turn).cloned().unwrap_or_default()
    }

    fn sources(&self, group: &[Unit<'_>]) -> Vec<SourceRef> {
        let shown = group.iter().flat_map(|unit| {
            let examples = unit.anchors.iter().map(|(anchor, _)| anchor.item_id);
            std::iter::once(unit.correction.item_id).chain(examples)
        });
        let named: BTreeSet<(&'static str, i64)> = shown
            .filter_map(|item| self.texts.get(&item))
            .flat_map(said_in)
            .collect();
        named
            .into_iter()
            .map(|(kind, id)| source(kind, id))
            .collect()
    }
}

fn said_in(item: &ItemText) -> Vec<(&'static str, i64)> {
    let turn = item.operator_turn_id.map(|id| ("turn", id));
    let request = item.request_id.map(|id| ("request", id));
    let exact: Vec<_> = turn.into_iter().chain(request).collect();
    if exact.is_empty() {
        return item
            .session_id
            .map(|id| ("session", id))
            .into_iter()
            .collect();
    }
    exact
}

async fn said(persist: &PersistHandle, asked: &[&Candidate<'_>]) -> Option<Said> {
    let turns: Vec<i64> = asked
        .iter()
        .map(|c| c.correction.corrected_turn_id)
        .collect();
    let done = match corrected_answers(persist, &turns).await {
        Ok(done) => done,
        Err(error) => {
            tracing::warn!(%error, "semantic: what the assistant had done was not read");
            HashMap::new()
        }
    };
    let texts = texts(persist, asked).await?;
    Some(Said { texts, done })
}

async fn texts(
    persist: &PersistHandle,
    asked: &[&Candidate<'_>],
) -> Option<HashMap<i64, ItemText>> {
    let mut ids: Vec<i64> = asked
        .iter()
        .flat_map(|c| {
            std::iter::once(c.correction.item_id).chain(c.anchors.iter().map(|a| a.item_id))
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    match persist.knowledge().semantic_item_texts(&ids).await {
        Ok(rows) => Some(rows.into_iter().map(|row| (row.id, row)).collect()),
        Err(error) => {
            tracing::warn!(%error, "semantic: the texts of the corrections were not read");
            None
        }
    }
}

struct Candidate<'a> {
    correction: &'a CorrectionForTagging,
    anchors: &'a [AnchorHit],
    tries: i64,
}

fn candidates<'a>(
    corrections: &'a [CorrectionForTagging],
    tops: &'a [Vec<AnchorHit>],
    earlier: &Unanswered,
) -> Vec<Candidate<'a>> {
    corrections
        .iter()
        .zip(tops)
        .filter(|(_, anchors)| anchors.iter().any(|a| !a.pattern.is_empty()))
        .map(|(correction, anchors)| Candidate {
            correction,
            anchors,
            tries: earlier.tries(correction.item_id),
        })
        .collect()
}

fn calls<'a, 'c>(candidates: &'a [Candidate<'c>]) -> Vec<Vec<&'a Candidate<'c>>> {
    let (alone, together): (Vec<_>, Vec<_>) =
        candidates.iter().partition(|c| c.tries >= ALONE_AFTER);
    together
        .chunks(GROUP)
        .map(<[_]>::to_vec)
        .chain(alone.into_iter().map(|c| vec![c]))
        .collect()
}

fn units<'a>(call: &[&Candidate<'a>], said: &Said) -> Vec<Unit<'a>> {
    call.iter()
        .map(|c| Unit {
            correction: c.correction,
            text: said.text(c.correction.item_id),
            done: said.done(c.correction.corrected_turn_id),
            anchors: c
                .anchors
                .iter()
                .map(|a| (a.clone(), said.text(a.item_id)))
                .collect(),
        })
        .collect()
}

fn unanswered_in(group: &[Unit<'_>], decided: &[Decided]) -> Vec<i64> {
    group
        .iter()
        .map(|unit| unit.correction.item_id)
        .filter(|id| !decided.iter().any(|(settled, _, _)| settled == id))
        .collect()
}

pub fn item_key(item_id: i64) -> String {
    format!("correction:{item_id}")
}

pub fn destination(item_id: i64) -> String {
    format!("pattern_assignment:{item_id}")
}

fn numbers(group: &[Unit<'_>]) -> Vec<(String, Value)> {
    let facts = state(group);
    group
        .iter()
        .enumerate()
        .map(|(at, unit)| {
            let numbers = of_correction(&facts["corrections"][at]);
            (question_key(unit.correction.item_id), numbers)
        })
        .collect()
}

fn subject(group: &[Unit<'_>], sources: Vec<SourceRef>) -> DecisionSubject {
    let items = group
        .iter()
        .map(|unit| {
            let correction = unit.correction;
            let item = ItemTrace {
                operator_turn_id: Some(correction.corrected_turn_id),
                request_id: correction.request_id,
                ..ItemTrace::of(item_key(correction.item_id))
            };
            (question_key(correction.item_id), item)
        })
        .collect();
    DecisionSubject {
        trace: Trace {
            trigger: Some("tag_job"),
            feature_version: Some("pattern_numbers_1".to_owned()),
            items,
            sources,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn effects(group: &[Unit<'_>], decided: &[Decided], applies: bool) -> Vec<ItemEffect> {
    group
        .iter()
        .map(|unit| {
            let id = unit.correction.item_id;
            let answer = decided.iter().find(|(settled, _, _)| *settled == id);
            let action = match answer {
                Some((_, Some(_), _)) if applies => "tagged",
                Some((_, None, _)) if applies => "left_untagged",
                _ => "none",
            };
            let mut effect = ItemEffect::new(question_key(id), CONSUMER, action);
            effect.effective =
                answer.map(|(_, pattern, _)| json!(pattern.as_deref().unwrap_or(NONE_KEY)));
            effect.destination = (action != "none").then(|| destination(id));
            effect
        })
        .collect()
}

async fn ask(decider: &Decider, group: &[Unit<'_>], said: &Said) -> (Asked, Vec<Decided>) {
    let asked = decider
        .ask(
            QUESTION_SET,
            with_numbers(state(group), numbers(group)),
            questions(group),
            subject(group, said.sources(group)),
            json!({ "min_pattern": MIN_PATTERN }),
        )
        .await;
    let decided = compose(&asked, group);
    let applied = if decided.iter().any(|(_, p, _)| p.is_some()) {
        "chosen"
    } else {
        "none"
    };
    let verdict = json!({
        "score": mean(&decided),
        "unanswered": unanswered_in(group, &decided),
    });
    decider
        .mark_items(
            &asked,
            asked.composed(verdict),
            applied,
            &effects(group, &decided, decider.applies()),
        )
        .await;
    (asked, decided)
}

pub async fn refine(
    decider: &Decider,
    earlier: &Unanswered,
    corrections: &[CorrectionForTagging],
    rows: &mut [NewAssignment],
    tops: &[Vec<AnchorHit>],
) -> HashSet<i64> {
    let candidates = candidates(corrections, tops, earlier);
    let calls = calls(&candidates);
    let within = &calls[..calls.len().min(MAX_CALLS)];
    let mut open: HashSet<i64> = candidates.iter().map(|c| c.correction.item_id).collect();
    if let Some(said) = said(decider.persist(), &within.concat()).await {
        for call in within {
            let group = units(call, &said);
            let (asked, decided) = ask(decider, &group, &said).await;
            if decider.applies() {
                apply(rows, &group, &decided);
            }
            for (id, _, _) in &decided {
                open.remove(id);
            }
            if asked.next_would_fail() {
                break;
            }
        }
    }
    if !decider.applies() {
        return HashSet::new();
    }
    open
}

#[cfg(test)]
#[path = "tag_decide_tests.rs"]
mod tests;
