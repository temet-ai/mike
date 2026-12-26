use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::tagger::AnchorHit;
use super::unanswered::Unanswered;
use crate::llm::decisions::env::{head_chars, tail_chars};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::semantic::{CorrectionForTagging, NewAssignment};

pub const POINT: &str = "semantic_tag";
pub const QUESTION_SET: &str = "semantic_tag_v1";
pub const NONE_KEY: &str = "none";
pub const MIN_PATTERN: f64 = 0.5;
const GROUP: usize = 6;
const MAX_CALLS: usize = 8;
const ALONE_AFTER: i64 = 3;
const TEXT_CHARS: usize = 500;
const DEFINITION_EXAMPLES: usize = 2;
const DEFINITION_CHARS: usize = 200;

type Decided = (i64, Option<String>, f64);

pub struct Unit<'a> {
    pub correction: &'a CorrectionForTagging,
    pub text: String,
    pub anchors: Vec<(AnchorHit, String)>,
}

fn question_key(item_id: i64) -> String {
    format!("correction_{item_id}")
}

fn patterns(unit: &Unit<'_>) -> Vec<String> {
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
                "pattern_examples": unit.anchors.iter().map(|(a, text)| json!({
                    "pattern": a.pattern,
                    "similarity": (a.similarity * 1000.0).round() / 1000.0,
                    "text": tail_chars(text, TEXT_CHARS),
                })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    })
}

pub fn compose(asked: &Asked, group: &[Unit<'_>]) -> Vec<Decided> {
    group
        .iter()
        .filter_map(|unit| {
            let (key, p) = asked.choice(&question_key(unit.correction.item_id))?;
            let id = unit.correction.item_id;
            if key == NONE_KEY || p < MIN_PATTERN {
                return Some((id, None, p));
            }
            patterns(unit)
                .iter()
                .any(|known| known == key)
                .then(|| (id, Some(key.to_owned()), p))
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

async fn texts(persist: &PersistHandle, asked: &[&Candidate<'_>]) -> Option<HashMap<i64, String>> {
    let mut ids: Vec<i64> = asked
        .iter()
        .flat_map(|c| {
            std::iter::once(c.correction.item_id).chain(c.anchors.iter().map(|a| a.item_id))
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    match persist.knowledge().semantic_item_texts(&ids).await {
        Ok(rows) => Some(rows.into_iter().collect()),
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

fn units<'a>(call: &[&Candidate<'a>], texts: &HashMap<i64, String>) -> Vec<Unit<'a>> {
    let text = |id: i64| texts.get(&id).cloned().unwrap_or_default();
    call.iter()
        .map(|c| Unit {
            correction: c.correction,
            text: text(c.correction.item_id),
            anchors: c
                .anchors
                .iter()
                .map(|a| (a.clone(), text(a.item_id)))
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

async fn ask(decider: &Decider, group: &[Unit<'_>]) -> (Asked, Vec<Decided>) {
    let asked = decider
        .ask(
            QUESTION_SET,
            state(group),
            questions(group),
            DecisionSubject::default(),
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
    decider.mark(&asked, asked.composed(verdict), applied).await;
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
    let (within, past_budget) = calls.split_at(calls.len().min(MAX_CALLS));
    let mut open: HashSet<i64> = candidates.iter().map(|c| c.correction.item_id).collect();
    let mut cut_short = true;
    if let Some(texts) = texts(decider.persist(), &within.concat()).await {
        cut_short = false;
        for call in within {
            let group = units(call, &texts);
            let (asked, decided) = ask(decider, &group).await;
            if decider.applies() {
                apply(rows, &group, &decided);
            }
            for (id, _, _) in &decided {
                open.remove(id);
            }
            if asked.next_would_fail() {
                cut_short = true;
                break;
            }
        }
    }
    if !decider.applies() {
        return HashSet::new();
    }
    if !cut_short {
        for never_asked in past_budget.iter().flatten().filter(|c| c.tries == 0) {
            open.remove(&never_asked.correction.item_id);
        }
    }
    open
}

#[cfg(test)]
#[path = "tag_decide_tests.rs"]
mod tests;
