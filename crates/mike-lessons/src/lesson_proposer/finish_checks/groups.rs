use chrono::Utc;
use serde::Serialize;

use crate::lesson_proposer::relate::{
    NEIGHBOUR_LIMIT, NEIGHBOUR_MAX_DISTANCE, WriteAction, WriteTimeVerdict,
};
use crate::semantic::embedder::cosine;
use crate::store::persistence::lessons::write_time::NeighbourLesson;

const STORED_IDS_END: i64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadFind {
    pub turn_id: i64,
    pub session_id: i64,
    pub project_id: i64,
    pub rule: String,
    pub kind: String,
    pub reason: String,
    pub missing: String,
    #[serde(skip)]
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StoredLesson {
    pub lesson_id: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    NewLesson {
        text: String,
        replaces: Vec<StoredLesson>,
    },
    EvidenceFor(StoredLesson),
    CoveredBy {
        file: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub project_id: i64,
    #[serde(flatten)]
    pub outcome: Outcome,
    pub finds: Vec<ReadFind>,
    #[serde(skip)]
    pub planned_id: i64,
    #[serde(skip)]
    pub embedding: Vec<f32>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Groups {
    pub groups: Vec<Group>,
    pub waiting: Vec<ReadFind>,
    #[serde(skip)]
    planned: i64,
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    (1.0 - cosine(a, b)) as f32
}

impl Group {
    fn as_neighbour(&self, find: &ReadFind) -> Option<NeighbourLesson> {
        let Outcome::NewLesson { text, .. } = &self.outcome else {
            return None;
        };
        let distance = distance(&self.embedding, &find.embedding);
        let near = self.project_id == find.project_id && distance <= NEIGHBOUR_MAX_DISTANCE;
        near.then(|| NeighbourLesson {
            id: self.planned_id,
            text: text.clone(),
            distance,
            source: "judge".to_owned(),
            created_at: Utc::now(),
            source_turn_id: Some(find.turn_id),
            session_id: Some(find.session_id),
        })
    }

    fn replaces(&self, id: i64) -> bool {
        matches!(&self.outcome, Outcome::NewLesson { replaces, .. }
            if replaces.iter().any(|lesson| lesson.lesson_id == id))
    }

    fn is_for(&self, id: i64) -> bool {
        self.planned_id == id
            || matches!(&self.outcome, Outcome::EvidenceFor(lesson) if lesson.lesson_id == id)
    }
}

fn stored(near: &[NeighbourLesson], id: i64) -> StoredLesson {
    let text = near
        .iter()
        .find(|lesson| lesson.id == id)
        .map(|lesson| lesson.text.clone())
        .unwrap_or_default();
    StoredLesson {
        lesson_id: id,
        text,
    }
}

fn is_like(waiting: &ReadFind, find: &ReadFind) -> bool {
    waiting.project_id == find.project_id
        && distance(&waiting.embedding, &find.embedding) <= NEIGHBOUR_MAX_DISTANCE
}

impl Groups {
    pub fn left_out_before(&self, find: &ReadFind) -> bool {
        self.waiting
            .iter()
            .any(|waiting| waiting.session_id != find.session_id && is_like(waiting, find))
    }

    pub fn nearest(&self, find: &ReadFind, stored: Vec<NeighbourLesson>) -> Vec<NeighbourLesson> {
        let mut near: Vec<_> = stored
            .into_iter()
            .filter(|lesson| !self.groups.iter().any(|group| group.replaces(lesson.id)))
            .chain(
                self.groups
                    .iter()
                    .filter_map(|group| group.as_neighbour(find)),
            )
            .collect();
        near.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        near.truncate(usize::try_from(NEIGHBOUR_LIMIT).unwrap_or(usize::MAX));
        near
    }

    pub fn wait(&mut self, find: ReadFind) {
        self.waiting.push(find);
    }

    pub fn write(
        &mut self,
        find: ReadFind,
        verdict: &WriteTimeVerdict,
        near: &[NeighbourLesson],
        embedding: Vec<f32>,
    ) {
        if let WriteAction::Discard { covered_by } = &verdict.action {
            let file = covered_by.clone();
            self.add(Outcome::CoveredBy { file }, embedding, vec![find]);
            return;
        }
        let rule = find.rule.clone();
        let finds = self.with_waiting(find);
        match &verdict.action {
            WriteAction::Skip { target } => self.give(stored(near, *target), embedding, finds),
            WriteAction::Replace { replacement } => {
                self.replace(replacement.clone(), verdict, near, embedding, finds);
            }
            WriteAction::Store | WriteAction::Discard { .. } => {
                let outcome = Outcome::NewLesson {
                    text: rule,
                    replaces: Vec::new(),
                };
                self.add(outcome, embedding, finds);
            }
        }
    }

    fn with_waiting(&mut self, find: ReadFind) -> Vec<ReadFind> {
        let (mut finds, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition::<Vec<_>, _>(|waiting| is_like(waiting, &find));
        self.waiting = waiting;
        finds.push(find);
        finds
    }

    fn give(&mut self, lesson: StoredLesson, embedding: Vec<f32>, mut finds: Vec<ReadFind>) {
        let known = self
            .groups
            .iter_mut()
            .find(|group| group.is_for(lesson.lesson_id));
        match known {
            Some(group) => group.finds.append(&mut finds),
            None => self.add(Outcome::EvidenceFor(lesson), embedding, finds),
        }
    }

    fn replace(
        &mut self,
        text: String,
        verdict: &WriteTimeVerdict,
        near: &[NeighbourLesson],
        embedding: Vec<f32>,
        mut finds: Vec<ReadFind>,
    ) {
        let mut replaces = Vec::new();
        for relation in &verdict.relations {
            if !matches!(relation.kind.as_str(), "supersedes" | "refines") {
                continue;
            }
            let id = relation.to_lesson_id;
            let (folded, kept) = std::mem::take(&mut self.groups)
                .into_iter()
                .partition::<Vec<_>, _>(|group| group.is_for(id));
            self.groups = kept;
            if id < STORED_IDS_END {
                replaces.push(stored(near, id));
            }
            for group in folded {
                finds.extend(group.finds);
                if let Outcome::NewLesson {
                    replaces: earlier, ..
                } = group.outcome
                {
                    replaces.extend(earlier);
                }
            }
        }
        self.add(Outcome::NewLesson { text, replaces }, embedding, finds);
    }

    fn add(&mut self, outcome: Outcome, embedding: Vec<f32>, finds: Vec<ReadFind>) {
        let Some(project_id) = finds.first().map(|find| find.project_id) else {
            return;
        };
        self.planned += 1;
        self.groups.push(Group {
            project_id,
            outcome,
            finds,
            planned_id: STORED_IDS_END + self.planned,
            embedding,
        });
    }
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod tests;
