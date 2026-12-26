use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::lent::Lent;
use super::relevance::{cosine, fingerprint};
use super::selection_model::{ActiveSelection, SelectionCall, SelectionEstimate, SelectionInputs};
use super::snapshot::InjectableLesson;

pub const MIN_JUDGED: i32 = 6;
pub const HOLD_BELOW: f32 = -0.10;
pub const HOLD_NEVER_USED_FROM: i32 = 20;

const STATE_CAPACITY: usize = 128;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LessonSituation {
    pub lesson_id: i64,
    pub applied_mean: Option<Vec<f32>>,
    pub applied_n: i32,
    pub beside_mean: Option<Vec<f32>>,
    pub beside_n: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SituationCall {
    Text,
    Hold(f32),
    Rank(f32),
}

impl SituationCall {
    pub fn score(self) -> Option<f32> {
        match self {
            Self::Text => None,
            Self::Hold(score) | Self::Rank(score) => Some(score),
        }
    }
}

#[derive(Debug, Default)]
pub struct Situations(Lent<LessonSituation>);

impl Situations {
    pub fn due(&self, now: Instant) -> bool {
        self.0.due(now)
    }

    pub fn replace(&mut self, rows: Vec<LessonSituation>, now: Instant) {
        self.0
            .replace(rows.into_iter().map(|row| (row.lesson_id, row)), now);
    }

    pub fn lose(&mut self, now: Instant) {
        self.0.lose(now);
    }

    pub fn forget(&mut self, lessons: &[i64]) {
        self.0.forget(lessons);
    }

    pub fn score(&self, lesson_id: i64, state: &[f32]) -> SituationCall {
        self.0
            .get(lesson_id, Instant::now())
            .map_or(SituationCall::Text, |lesson| call_for(lesson, state))
    }
}

pub fn call_for(lesson: &LessonSituation, state: &[f32]) -> SituationCall {
    if lesson.applied_n + lesson.beside_n < MIN_JUDGED {
        return SituationCall::Text;
    }
    match (&lesson.applied_mean, &lesson.beside_mean) {
        (Some(used), Some(not_used)) => {
            let score = cosine(state, used) - cosine(state, not_used);
            if score < HOLD_BELOW {
                SituationCall::Hold(score)
            } else {
                SituationCall::Rank(score)
            }
        }
        (Some(used), None) => SituationCall::Rank(cosine(state, used)),
        (None, Some(not_used)) if lesson.beside_n >= HOLD_NEVER_USED_FROM => {
            SituationCall::Hold(-cosine(state, not_used))
        }
        (None, _) => SituationCall::Text,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedState {
    pub session: String,
    pub key: String,
    pub prompt: String,
}

impl WantedState {
    pub fn new(session: &str, query: &str, prompt: &str) -> Self {
        Self {
            session: session.to_owned(),
            key: fingerprint(query),
            prompt: prompt.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateNow {
    pub prompt: Vec<f32>,
    pub recent: Vec<f32>,
}

impl StateNow {
    pub fn of(prompt: &[f32], earlier: &[Vec<f32>]) -> Self {
        Self {
            recent: mean_state(prompt, earlier),
            prompt: prompt.to_vec(),
        }
    }
}

#[derive(Debug, Default)]
pub struct SessionStates {
    by_session: HashMap<String, (String, StateNow)>,
    wanted: VecDeque<WantedState>,
}

impl SessionStates {
    pub fn of(&self, session: &str, key: &str) -> Option<&StateNow> {
        self.by_session
            .get(session)
            .filter(|(noted, _)| noted == key)
            .map(|(_, state)| state)
    }

    pub fn want(&mut self, wanted: WantedState) {
        self.wanted.retain(|older| older.session != wanted.session);
        let noted = self.of(&wanted.session, &wanted.key).is_some();
        if !noted && self.wanted.len() < STATE_CAPACITY {
            self.wanted.push_back(wanted);
        }
    }

    pub fn take_wanted(&mut self, limit: usize) -> Vec<WantedState> {
        let count = self.wanted.len().min(limit);
        self.wanted.drain(..count).collect()
    }

    pub fn note(&mut self, session: &str, key: String, state: StateNow) {
        if self.by_session.len() >= STATE_CAPACITY
            && !self.by_session.contains_key(session)
            && let Some(other) = self.by_session.keys().next().cloned()
        {
            self.by_session.remove(&other);
        }
        self.by_session.insert(session.to_owned(), (key, state));
    }

    pub fn forget(&mut self) {
        self.by_session.clear();
    }
}

pub fn mean_state(prompt: &[f32], earlier: &[Vec<f32>]) -> Vec<f32> {
    let turns: Vec<&[f32]> = std::iter::once(prompt)
        .chain(earlier.iter().map(Vec::as_slice))
        .filter(|turn| turn.len() == prompt.len())
        .collect();
    let count = turns.len() as f32;
    (0..prompt.len())
        .map(|at| turns.iter().filter_map(|turn| turn.get(at)).sum::<f32>() / count)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChosenBy {
    Situation,
    Text,
    Step,
}

impl ChosenBy {
    pub fn code(self) -> &'static str {
        match self {
            Self::Situation => "situation",
            Self::Text => "text",
            Self::Step => "step",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawStage {
    Model,
    Learned,
    Match,
    Step,
}

impl DrawStage {
    pub fn code(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Learned => "learned",
            Self::Match => "match",
            Self::Step => "step",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Draw {
    pub stage: DrawStage,
    pub chance: f64,
    pub drawn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub rule: ChosenBy,
    pub situation: Option<f32>,
    #[serde(default)]
    pub revision: Option<i32>,
    #[serde(default)]
    pub fan: Option<u32>,
    #[serde(default)]
    pub by_words: Option<bool>,
    #[serde(default)]
    pub inputs: Option<SelectionInputs>,
    #[serde(default)]
    pub selection: Option<SelectionEstimate>,
    #[serde(default)]
    pub draw: Option<Draw>,
}

impl Choice {
    pub const TEXT: Self = Self {
        rule: ChosenBy::Text,
        situation: None,
        revision: None,
        fan: None,
        by_words: None,
        inputs: None,
        selection: None,
        draw: None,
    };

    pub fn by_situation(score: f32) -> Self {
        Self {
            rule: ChosenBy::Situation,
            situation: Some(score),
            ..Self::TEXT
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub lesson: &'a InjectableLesson,
    pub relevance: f32,
    pub choice: Choice,
}

impl Placed<'_> {
    pub fn call(&self) -> SelectionCall {
        self.choice
            .selection
            .map_or(SelectionCall::Ask, |selection| selection.call)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Judged<'a> {
    pub placed: Placed<'a>,
    pub call: SituationCall,
}

#[derive(Debug, Clone, Copy)]
pub struct Known {
    pub inputs: SelectionInputs,
    pub call: SituationCall,
    pub by_words: bool,
    pub shows_both: bool,
}

pub fn judged<'a>(
    model: Option<&ActiveSelection>,
    above: &[(&'a InjectableLesson, f32)],
    known: impl Fn(&InjectableLesson) -> Known,
) -> Vec<Judged<'a>> {
    let fan = u32::try_from(above.len()).unwrap_or(u32::MAX);
    above
        .iter()
        .map(|&(lesson, relevance)| {
            let Known {
                inputs,
                call,
                by_words,
                shows_both,
            } = known(lesson);
            let rule = match call {
                SituationCall::Text => Choice::TEXT,
                SituationCall::Hold(score) | SituationCall::Rank(score) => {
                    Choice::by_situation(score)
                }
            };
            let choice = Choice {
                revision: Some(lesson.revision),
                fan: Some(fan),
                by_words: Some(by_words),
                inputs: Some(inputs),
                selection: model
                    .filter(|_| shows_both)
                    .map(|model| model.estimate(&inputs)),
                ..rule
            };
            Judged {
                placed: Placed {
                    lesson,
                    relevance,
                    choice,
                },
                call,
            }
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Sorted<'a> {
    pub likely: Vec<Placed<'a>>,
    pub situation_held: Vec<Placed<'a>>,
    pub unlikely: Vec<Placed<'a>>,
}

pub fn sorted<'a>(judged: Vec<Judged<'a>>, topic_only: Option<&HashSet<i64>>) -> Sorted<'a> {
    let mut ranked = Vec::new();
    let mut by_text = Vec::new();
    let mut held = Sorted::default();
    for Judged { placed, call } in judged {
        let by_the_fit = if is_topic_line(&placed, topic_only) {
            SelectionCall::Ask
        } else {
            placed.call()
        };
        match (by_the_fit, call) {
            (SelectionCall::Hold, _) => held.unlikely.push(placed),
            (SelectionCall::Ask, SituationCall::Hold(_)) => held.situation_held.push(placed),
            (_, SituationCall::Rank(score)) => ranked.push((score, placed)),
            (_, SituationCall::Hold(_) | SituationCall::Text) => by_text.push(placed),
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    held.likely = ranked
        .into_iter()
        .map(|(_, placed)| placed)
        .chain(by_text)
        .collect();
    held
}

fn is_topic_line(placed: &Placed<'_>, topic_only: Option<&HashSet<i64>>) -> bool {
    let lesson = placed.lesson;
    lesson.topic.is_some() && topic_only.is_some_and(|ids| ids.contains(&lesson.id))
}

pub fn best_probability(placed: &[Placed<'_>], topic_only: Option<&HashSet<i64>>) -> Option<f32> {
    placed
        .iter()
        .filter(|placed| !is_topic_line(placed, topic_only))
        .filter_map(|placed| placed.choice.selection?.useful)
        .map(|useful| useful as f32)
        .max_by(f32::total_cmp)
}

#[cfg(test)]
#[path = "situation_order_tests.rs"]
mod order_tests;
