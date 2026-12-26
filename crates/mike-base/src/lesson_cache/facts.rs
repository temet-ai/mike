use std::collections::{HashMap, HashSet};

use super::relevance::{Ask, Considered, LeftAt, State, cosine};
use super::selection_model::{LessonKind, SelectionInputs};
use super::situation::{Judged, Known, Placed, SituationCall, Sorted};
use super::snapshot::InjectableLesson;
use super::wording::{Wording, lexical};

const SEMANTIC_FLOOR: f32 = 0.40;

pub(super) struct Facts<'s, 'q> {
    pub state: Option<&'s State>,
    pub key: &'s str,
    pub wording: Wording,
    pub ask: &'s Ask<'q>,
    pub provable: &'s HashSet<i64>,
}

impl Facts<'_, '_> {
    pub fn semantic_ready(&self) -> bool {
        self.state
            .is_some_and(|state| state.queries.contains_key(self.key))
    }

    fn meaning(&self, lesson_id: i64) -> Option<f32> {
        let state = self.state?;
        let query = state.queries.get(self.key)?;
        Some(cosine(query, state.documents.get(&lesson_id)?))
    }

    pub fn score(&self, weights: &HashMap<String, f32>, lesson: &InjectableLesson) -> f32 {
        let words = lexical(weights, &lesson.text);
        let matched = match self.meaning(lesson.id) {
            Some(meaning) if meaning >= SEMANTIC_FLOOR => words + meaning,
            Some(_) => 0.0,
            None => words,
        };
        matched * self.state.map_or(1.0, |s| s.outcomes.weight(lesson.id))
    }

    pub fn known(&self, lesson: &InjectableLesson) -> Known {
        let now = self
            .state
            .and_then(|state| state.states.of(self.ask.session, self.key));
        let call = self
            .state
            .zip(now)
            .map_or(SituationCall::Text, |(state, now)| {
                state.situations.score(lesson.id, &now.recent)
            });
        let document = self.state.and_then(|s| s.documents.get(&lesson.id));
        let near = |at: &[f32]| document.map(|document| f64::from(cosine(at, document)));
        let inputs = SelectionInputs {
            prompt_match: now.and_then(|now| near(&now.prompt)),
            recent_match: now.and_then(|now| near(&now.recent)),
            situation: call.score().map(f64::from),
            names_match: self.wording.names_match(&lesson.text),
            words_match: self.wording.words_match(&lesson.text),
            record: self
                .state
                .map(|state| state.outcomes.record(lesson.id))
                .unwrap_or_default(),
            kind: LessonKind::of(&lesson.kind),
            situational: lesson.situational,
            program: self.ask.program,
            chars: u32::try_from(lesson.text.chars().count()).unwrap_or(u32::MAX),
        };
        Known {
            inputs,
            call,
            by_words: self.meaning(lesson.id).is_none(),
            shows_both: self.provable.contains(&lesson.id),
        }
    }
}

pub(super) fn considered<'a>(
    found: &Sorted<'a>,
    chosen: &[Placed<'a>],
    nearest: Vec<Judged<'a>>,
) -> Vec<Considered<'a>> {
    let left = |rows: &[Placed<'a>], left_at| {
        rows.iter()
            .map(|placed| Considered {
                placed: *placed,
                left_at,
            })
            .collect::<Vec<_>>()
    };
    let taken: HashSet<i64> = chosen.iter().map(|placed| placed.lesson.id).collect();
    let over: Vec<Placed<'a>> = found
        .likely
        .iter()
        .copied()
        .filter(|placed| !taken.contains(&placed.lesson.id))
        .collect();
    let nearest: Vec<Placed<'a>> = nearest.into_iter().map(|one| one.placed).collect();
    [
        left(chosen, LeftAt::Chosen),
        left(&over, LeftAt::OverBudget),
        left(&found.unlikely, LeftAt::Unlikely),
        left(&found.situation_held, LeftAt::SituationHeld),
        left(&nearest, LeftAt::BelowFloor),
    ]
    .concat()
}
