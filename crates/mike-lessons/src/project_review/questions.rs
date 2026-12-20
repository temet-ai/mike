use std::collections::{BTreeMap, BTreeSet};

use super::text::{chars, ids, shortened};

pub const MAX_SHOWN: usize = 10;
pub const ROOM: usize = 4_000;
pub const MAX_OPENED: usize = 5;
pub const QUESTION_CHARS: usize = 220;
pub const WAITS_FOR_CHARS: usize = 100;
pub const MAX_EVIDENCE: usize = 10;
const FROM_BATCH: usize = 6;
const IN_TURN: usize = 4;
const PROJECT_CHARS: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OpenQuestion {
    pub id: i64,
    pub lesson_id: i64,
    pub question: String,
    pub waits_for: String,
    pub evidence: Vec<i64>,
    pub source_project: Option<String>,
    pub last_shown_by: Option<i64>,
}

impl OpenQuestion {
    fn new_from_merge(&self) -> bool {
        self.source_project.is_some() && self.last_shown_by.is_none()
    }

    pub fn render(&self) -> String {
        let from = self.source_project.as_ref().map_or_else(String::new, |p| {
            format!(" (from {})", shortened(p, PROJECT_CHARS))
        });
        format!(
            "- Q{} on L{}{from}: {} Waits for: {} [{}]\n",
            self.id,
            self.lesson_id,
            self.question,
            self.waits_for,
            ids(&self.evidence)
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picked {
    pub shown: Vec<OpenQuestion>,
    pub open: usize,
    pub left_of_merges: BTreeMap<String, usize>,
}

pub fn room_needed(open: &[OpenQuestion]) -> usize {
    let mut size = 0;
    for question in open {
        size += chars(&question.render());
        if size >= ROOM {
            return ROOM;
        }
    }
    size
}

struct Choice<'a> {
    taken: Vec<&'a OpenQuestion>,
    room: usize,
}

impl<'a> Choice<'a> {
    fn add(&mut self, question: &'a OpenQuestion) -> bool {
        if self.taken.iter().any(|taken| taken.id == question.id) {
            return false;
        }
        let size = chars(&question.render());
        if self.taken.len() >= MAX_SHOWN || size > self.room {
            return false;
        }
        self.room -= size;
        self.taken.push(question);
        true
    }

    fn add_up_to(&mut self, limit: usize, from: impl Iterator<Item = &'a OpenQuestion>) {
        let mut added = 0;
        for question in from {
            if added == limit {
                return;
            }
            added += usize::from(self.add(question));
        }
    }
}

pub fn pick(open: &[OpenQuestion], in_batch: &BTreeSet<i64>) -> Picked {
    let mut oldest: Vec<&OpenQuestion> = open.iter().collect();
    oldest.sort_by_key(|q| (q.last_shown_by.is_some(), q.last_shown_by, q.id));
    let mut choice = Choice {
        taken: Vec::new(),
        room: ROOM,
    };
    choice.add_up_to(MAX_SHOWN, one_of_each_project(&oldest).into_iter());
    choice.add_up_to(IN_TURN, oldest.iter().copied());
    let on_batch = oldest
        .iter()
        .copied()
        .filter(|q| in_batch.contains(&q.lesson_id));
    choice.add_up_to(FROM_BATCH, on_batch);
    choice.add_up_to(MAX_SHOWN, oldest.iter().copied());
    let shown: Vec<OpenQuestion> = choice.taken.into_iter().cloned().collect();
    let mut left_of_merges = BTreeMap::new();
    for question in open.iter().filter(|q| q.new_from_merge()) {
        if !shown.iter().any(|s| s.id == question.id) {
            let project = question.source_project.clone().unwrap_or_default();
            *left_of_merges.entry(project).or_default() += 1;
        }
    }
    Picked {
        shown,
        open: open.len(),
        left_of_merges,
    }
}

fn one_of_each_project<'a>(oldest: &[&'a OpenQuestion]) -> Vec<&'a OpenQuestion> {
    let mut turns: BTreeMap<&str, usize> = BTreeMap::new();
    let mut merged: Vec<(usize, &'a OpenQuestion)> = Vec::new();
    for question in oldest.iter().filter(|q| q.new_from_merge()) {
        let project = question.source_project.as_deref().unwrap_or_default();
        let turn = turns.entry(project).or_default();
        merged.push((*turn, question));
        *turn += 1;
    }
    merged.sort_by_key(|(turn, _)| *turn);
    merged.into_iter().map(|(_, question)| question).collect()
}

impl Picked {
    pub fn render(&self) -> String {
        self.shown.iter().map(OpenQuestion::render).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(id: i64, lesson_id: i64) -> OpenQuestion {
        OpenQuestion {
            id,
            lesson_id,
            question: format!("{id} {}?", "q".repeat(200)),
            waits_for: "w".repeat(WAITS_FOR_CHARS),
            evidence: (0..10).map(|n| 10_000_000 + n).collect(),
            source_project: None,
            last_shown_by: None,
        }
    }

    #[test]
    fn thirty_five_questions_are_each_asked_within_nine_calls() {
        let mut questions: Vec<OpenQuestion> = (1..=35).map(|id| open(id, id)).collect();
        let in_batch: BTreeSet<i64> = (30..=35).collect();
        let mut asked = BTreeSet::new();
        for call in 1..=9 {
            let picked = pick(&questions, &in_batch);
            assert!(picked.shown.len() <= MAX_SHOWN);
            assert!(chars(&picked.render()) <= ROOM);
            assert!(chars(&picked.render()) <= room_needed(&questions));
            for shown in &picked.shown {
                asked.insert(shown.id);
                if let Some(q) = questions.iter_mut().find(|q| q.id == shown.id) {
                    q.last_shown_by = Some(call);
                }
            }
        }
        assert_eq!(asked.len(), 35);
    }

    #[test]
    fn questions_of_a_merge_come_first_one_of_each_project_in_turn() {
        let mut questions: Vec<OpenQuestion> = (1..=20).map(|id| open(id, id)).collect();
        for question in &mut questions[4..] {
            question.source_project = Some(if question.id <= 16 { "b" } else { "c" }.to_owned());
        }
        let picked = pick(&questions, &(1..=4).collect());
        let from: Vec<&str> = picked
            .shown
            .iter()
            .filter_map(|q| q.source_project.as_deref())
            .collect();
        assert_eq!(from.len(), picked.shown.len());
        assert_eq!(from[..6], ["b", "c", "b", "c", "b", "c"]);
        let left: usize = picked.left_of_merges.values().sum();
        assert_eq!(left + picked.shown.len(), 16);
    }

    #[test]
    fn short_questions_fill_six_places_from_the_batch_and_four_in_turn() {
        let mut questions: Vec<OpenQuestion> = (1..=20).map(|id| open(id, id)).collect();
        for question in &mut questions {
            question.question = "Does it apply?".to_owned();
        }
        let picked = pick(&questions, &(11..=20).collect());
        let shown: Vec<i64> = picked.shown.iter().map(|q| q.id).collect();
        assert_eq!(shown, [1, 2, 3, 4, 11, 12, 13, 14, 15, 16]);
    }
}
