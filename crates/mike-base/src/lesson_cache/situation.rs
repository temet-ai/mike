use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::relevance::{cosine, fingerprint};
use super::snapshot::InjectableLesson;
use super::use_probability::{UseCalibration, UseEstimate, UseInputs, UseRecord};

pub const MIN_JUDGED: i32 = 6;
pub const HOLD_BELOW: f32 = -0.10;
pub const HOLD_NEVER_USED_FROM: i32 = 20;

const RELOAD_EVERY: Duration = Duration::from_secs(600);
const STATE_CAPACITY: usize = 128;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LessonSituation {
    pub lesson_id: i64,
    pub used_mean: Option<Vec<f32>>,
    pub used_n: i32,
    pub not_used_mean: Option<Vec<f32>>,
    pub not_used_n: i32,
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
pub struct Situations {
    by_lesson: HashMap<i64, LessonSituation>,
    loaded_at: Option<Instant>,
}

impl Situations {
    pub fn due(&self, now: Instant) -> bool {
        self.loaded_at
            .is_none_or(|at| now.duration_since(at) >= RELOAD_EVERY)
    }

    pub fn replace(&mut self, rows: Vec<LessonSituation>, now: Instant) {
        self.by_lesson = rows.into_iter().map(|row| (row.lesson_id, row)).collect();
        self.loaded_at = Some(now);
    }

    pub fn touch(&mut self, now: Instant) {
        self.loaded_at = Some(now);
    }

    pub fn score(&self, lesson_id: i64, state: &[f32]) -> SituationCall {
        self.by_lesson
            .get(&lesson_id)
            .map_or(SituationCall::Text, |lesson| call_for(lesson, state))
    }
}

fn call_for(lesson: &LessonSituation, state: &[f32]) -> SituationCall {
    if lesson.used_n + lesson.not_used_n < MIN_JUDGED {
        return SituationCall::Text;
    }
    match (&lesson.used_mean, &lesson.not_used_mean) {
        (Some(used), Some(not_used)) => {
            let score = cosine(state, used) - cosine(state, not_used);
            if score < HOLD_BELOW {
                SituationCall::Hold(score)
            } else {
                SituationCall::Rank(score)
            }
        }
        (Some(used), None) => SituationCall::Rank(cosine(state, used)),
        (None, Some(not_used)) if lesson.not_used_n >= HOLD_NEVER_USED_FROM => {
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

#[derive(Debug, Default)]
pub struct SessionStates {
    by_session: HashMap<String, (String, Vec<f32>)>,
    wanted: VecDeque<WantedState>,
}

impl SessionStates {
    pub fn of(&self, session: &str, key: &str) -> Option<&[f32]> {
        self.by_session
            .get(session)
            .filter(|(noted, _)| noted == key)
            .map(|(_, state)| state.as_slice())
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

    pub fn note(&mut self, session: &str, key: String, state: Vec<f32>) {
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
}

impl ChosenBy {
    pub fn code(self) -> &'static str {
        match self {
            Self::Situation => "situation",
            Self::Text => "text",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub rule: ChosenBy,
    pub situation: Option<f32>,
    #[serde(default)]
    pub estimate: Option<UseEstimate>,
}

impl Choice {
    pub const TEXT: Self = Self {
        rule: ChosenBy::Text,
        situation: None,
        estimate: None,
    };

    pub fn by_situation(score: f32) -> Self {
        Self {
            rule: ChosenBy::Situation,
            situation: Some(score),
            estimate: None,
        }
    }

    fn estimated(self, estimate: UseEstimate) -> Self {
        Self {
            estimate: Some(estimate),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub lesson: &'a InjectableLesson,
    pub relevance: f32,
    pub choice: Choice,
}

#[derive(Debug, Clone, Copy)]
pub struct Judged<'a> {
    pub lesson: &'a InjectableLesson,
    pub relevance: f32,
    pub call: SituationCall,
    pub estimate: UseEstimate,
}

#[derive(Debug, Clone, Copy)]
pub struct Known {
    pub record: UseRecord,
    pub call: SituationCall,
    pub by_words: bool,
}

pub fn estimates<'a>(
    calibration: &UseCalibration,
    above: &[(&'a InjectableLesson, f32)],
    known: impl Fn(i64) -> Known,
) -> Vec<Judged<'a>> {
    let fan = u32::try_from(above.len()).unwrap_or(u32::MAX);
    above
        .iter()
        .map(|&(lesson, relevance)| {
            let Known {
                record,
                call,
                by_words,
            } = known(lesson.id);
            let inputs = UseInputs {
                score: f64::from(relevance),
                record,
                fan: Some(fan),
                situation: call.score().map(f64::from),
                by_words,
            };
            Judged {
                lesson,
                relevance,
                call,
                estimate: calibration.estimate(&inputs),
            }
        })
        .collect()
}

pub fn place<'a>(judged: &[Judged<'a>]) -> Vec<Placed<'a>> {
    let mut by_situation = Vec::new();
    let mut by_text = Vec::new();
    for found in judged {
        let placed = |choice: Choice| Placed {
            lesson: found.lesson,
            relevance: found.relevance,
            choice: choice.estimated(found.estimate),
        };
        match found.call {
            SituationCall::Hold(_) => {}
            SituationCall::Rank(score) => {
                by_situation.push((score, placed(Choice::by_situation(score))));
            }
            SituationCall::Text => by_text.push(placed(Choice::TEXT)),
        }
    }
    by_situation.sort_by(|a, b| b.0.total_cmp(&a.0));
    by_situation
        .into_iter()
        .map(|(_, placed)| placed)
        .chain(by_text)
        .collect()
}

fn is_topic_line(placed: &Placed<'_>, topic_only: Option<&HashSet<i64>>) -> bool {
    let lesson = placed.lesson;
    lesson.topic.is_some() && topic_only.is_some_and(|ids| ids.contains(&lesson.id))
}

pub fn best_probability(placed: &[Placed<'_>], topic_only: Option<&HashSet<i64>>) -> Option<f32> {
    placed
        .iter()
        .filter(|placed| !is_topic_line(placed, topic_only))
        .filter_map(|placed| placed.choice.estimate)
        .map(|estimate| estimate.probability as f32)
        .max_by(f32::total_cmp)
}

pub fn likely<'a>(
    calibration: &UseCalibration,
    placed: &[Placed<'a>],
    topic_only: Option<&HashSet<i64>>,
) -> Vec<Placed<'a>> {
    placed
        .iter()
        .copied()
        .filter(|placed| {
            is_topic_line(placed, topic_only)
                || placed
                    .choice
                    .estimate
                    .is_none_or(|estimate| calibration.passes(&estimate))
        })
        .collect()
}
