use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::{Compared, beside_the_requests};
use crate::llm::decisions::point::{Asked, Decider, noul, point_mode};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::state::AppState;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::improvement::repeats::PushbackPrompt;
use crate::store::persistence::improvement::repeats_kept::{
    AskedQuestion, NewPairAnswer, PairAnswer,
};
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) const POINT: &str = "repeats_group";
pub(super) const QUESTION_SET: &str = "repeats_group_v2";
pub(super) const MIN_SAME: f64 = 0.8;
const BAND_BELOW: f32 = 0.10;
const BAND_ABOVE: f32 = 0.05;
const GROUP: usize = 5;
const MAX_CALLS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pair {
    pub i: usize,
    pub j: usize,
    pub cosine: f32,
}

fn question_key(n: usize) -> String {
    format!("pair_{n}")
}

pub(super) fn borderline(sim: &[Vec<f32>], threshold: f32) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for (i, row) in sim.iter().enumerate() {
        for (j, cosine) in row.iter().enumerate().skip(i + 1) {
            if *cosine >= threshold - BAND_BELOW && *cosine <= threshold + BAND_ABOVE {
                pairs.push(Pair {
                    i,
                    j,
                    cosine: *cosine,
                });
            }
        }
    }
    pairs.sort_by(|a, b| {
        (a.cosine - threshold)
            .abs()
            .total_cmp(&(b.cosine - threshold).abs())
            .then(a.i.cmp(&b.i))
            .then(a.j.cmp(&b.j))
    });
    pairs
}

fn question(n: usize) -> Question {
    noul(
        &format!("Is message B of pair {n} the same request as message A, restated?"),
        "both messages ask for the same thing, in different words or after a first attempt failed",
        "the messages ask for different things, even if they share a topic",
    )
}

pub(super) fn questions(count: usize) -> BTreeMap<String, Question> {
    (0..count).map(|n| (question_key(n), question(n))).collect()
}

pub(super) fn asked_question() -> AskedQuestion {
    AskedQuestion {
        set: QUESTION_SET,
        wording: json!(question(0)),
    }
}

pub(super) fn state(group: &[(&PushbackPrompt, &PushbackPrompt)]) -> Value {
    json!({
        "pairs": group
            .iter()
            .enumerate()
            .map(|(n, (a, b))| json!({ "pair": n, "message_a": a.text, "message_b": b.text }))
            .collect::<Vec<_>>(),
    })
}

pub(super) fn compose(asked: &Asked, count: usize) -> Option<Vec<Option<f64>>> {
    if asked.error.is_some() || asked.answers.is_empty() {
        return None;
    }
    Some((0..count).map(|n| asked.noul(&question_key(n))).collect())
}

fn applied_score(answers: &[Option<f64>]) -> f64 {
    let sure: Vec<f64> = answers
        .iter()
        .flatten()
        .map(|p| if *p >= MIN_SAME { *p } else { 1.0 - *p })
        .collect();
    if sure.is_empty() {
        return 0.0;
    }
    sure.iter().sum::<f64>() / sure.len() as f64
}

fn text_pair(a: &str, b: &str) -> (String, String) {
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    (first.to_owned(), second.to_owned())
}

#[derive(Debug, Default)]
pub(super) struct Answers(HashMap<(String, String), Option<f64>>);

impl Answers {
    pub(super) fn of(kept: Vec<PairAnswer>) -> Self {
        let mut answers = Self::default();
        for answer in kept {
            answers.add(&answer.text_a, &answer.text_b, answer.same);
        }
        answers
    }

    fn add(&mut self, a: &str, b: &str, same: Option<f64>) {
        self.0.insert(text_pair(a, b), same);
    }

    pub(super) fn unanswered(&self, kept: &[PushbackPrompt], closest: Vec<Pair>) -> Vec<Pair> {
        let mut seen = HashSet::new();
        closest
            .into_iter()
            .map(|pair| (text_pair(&kept[pair.i].text, &kept[pair.j].text), pair))
            .filter(|(texts, _)| seen.insert(texts.clone()))
            .take(GROUP * MAX_CALLS)
            .filter(|(texts, _)| !self.0.contains_key(texts))
            .map(|(_, pair)| pair)
            .collect()
    }

    pub(super) fn write_into(&self, kept: &[PushbackPrompt], sim: &mut [Vec<f32>]) {
        let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, prompt) in kept.iter().enumerate() {
            places.entry(&prompt.text).or_default().push(at);
        }
        let none = Vec::new();
        let given = self
            .0
            .iter()
            .filter_map(|(texts, same)| Some((texts, (*same)?)));
        for ((a, b), same) in given {
            let value = if same >= MIN_SAME { 1.0 } else { 0.0 };
            for &i in places.get(a.as_str()).unwrap_or(&none) {
                for &j in places.get(b.as_str()).unwrap_or(&none) {
                    sim[i][j] = value;
                    sim[j][i] = value;
                }
            }
        }
    }
}

pub(super) struct Judge {
    persist: PersistHandle,
    decider: Option<Decider>,
    applies: bool,
}

impl Judge {
    pub(super) fn that_asks(state: &AppState, persist: &PersistHandle) -> Option<Self> {
        let decider = state.decision_env().and_then(|env| env.decider(POINT));
        Self::with(state, persist, decider)
    }

    pub(super) fn that_remembers(state: &AppState, persist: &PersistHandle) -> Option<Self> {
        Self::with(state, persist, None)
    }

    fn with(state: &AppState, persist: &PersistHandle, decider: Option<Decider>) -> Option<Self> {
        let decisions_on = state.in_force.toggles().decisions;
        let mode = point_mode(decisions_on, &state.in_force.settings(), POINT)?;
        Some(Self {
            persist: persist.clone(),
            decider,
            applies: mode == DecisionMode::On,
        })
    }

    pub(super) async fn refine(
        &self,
        mut compared: Compared,
        threshold: f32,
    ) -> Result<Compared, PersistError> {
        let mut answers = self.kept_answers(&compared.kept).await?;
        if let Some(decider) = &self.decider {
            let closest;
            (compared, closest) = beside_the_requests(move || {
                let closest = borderline(&compared.sim, threshold);
                (compared, closest)
            })
            .await?;
            let kept = &compared.kept;
            let pairs = answers.unanswered(kept, closest);
            self.ask(decider, kept, &pairs, threshold, &mut answers)
                .await?;
        }
        if self.applies {
            answers.write_into(&compared.kept, &mut compared.sim);
        }
        Ok(compared)
    }

    async fn kept_answers(&self, kept: &[PushbackPrompt]) -> Result<Answers, PersistError> {
        let texts: Vec<String> = kept.iter().map(|p| p.text.clone()).collect();
        let answers = self
            .persist
            .eval()
            .repeat_pair_answers(&asked_question(), &texts)
            .await?;
        Ok(Answers::of(answers))
    }

    async fn ask(
        &self,
        decider: &Decider,
        kept: &[PushbackPrompt],
        pairs: &[Pair],
        threshold: f32,
        answers: &mut Answers,
    ) -> Result<(), PersistError> {
        for chunk in pairs.chunks(GROUP) {
            let group: Vec<(&PushbackPrompt, &PushbackPrompt)> =
                chunk.iter().map(|p| (&kept[p.i], &kept[p.j])).collect();
            let asked = decider
                .ask(
                    QUESTION_SET,
                    state(&group),
                    questions(group.len()),
                    DecisionSubject::default(),
                    json!({ "min_same": MIN_SAME, "cosine_threshold": threshold }),
                )
                .await;
            let same = compose(&asked, group.len());
            let applied = if same.is_some() { "chosen" } else { "none" };
            let score = same.as_deref().map_or(0.0, applied_score);
            decider
                .mark(&asked, asked.composed(json!({ "score": score })), applied)
                .await;
            let Some(same) = same else {
                break;
            };
            self.keep(&asked, &group, &same, answers).await?;
        }
        Ok(())
    }

    async fn keep(
        &self,
        asked: &Asked,
        group: &[(&PushbackPrompt, &PushbackPrompt)],
        same: &[Option<f64>],
        answers: &mut Answers,
    ) -> Result<(), PersistError> {
        let new: Vec<NewPairAnswer<'_>> = group
            .iter()
            .zip(same)
            .map(|((a, b), same)| NewPairAnswer {
                a: (a.turn_id, &a.text),
                b: (b.turn_id, &b.text),
                same: *same,
            })
            .collect();
        self.persist
            .eval()
            .keep_repeat_pair_answers(&asked_question(), asked.record_id, &new)
            .await?;
        for answer in &new {
            answers.add(answer.a.1, answer.b.1, answer.same);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "pairs_tests.rs"]
mod tests;
