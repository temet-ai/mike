use serde::Serialize;

use super::compare::{Compared, Decision, MAX_DISTANCE, NEAREST, Near, NearFind, NearLesson};
use super::reach::Reach;
use crate::semantic::embedder::cosine;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadFind {
    pub turn_id: i64,
    pub session_id: i64,
    pub project_id: i64,
    pub rule: String,
    pub kind: String,
    pub reason: String,
    pub missing: String,
    pub compared: Vec<Compared>,
    #[serde(skip)]
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    NewLesson,
    EvidenceFor { lesson_id: i64 },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    #[serde(flatten)]
    pub outcome: Outcome,
    pub text: String,
    pub project_id: i64,
    pub shared: bool,
    pub becomes_shared: bool,
    pub finds: Vec<ReadFind>,
    #[serde(skip)]
    lesson: NearLesson,
    #[serde(skip)]
    embedding: Vec<f32>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Groups {
    pub groups: Vec<Group>,
    pub waiting: Vec<ReadFind>,
    #[serde(skip)]
    pub no_project: i64,
}

fn planned_id(group: usize) -> i64 {
    -1 - i64::try_from(group).unwrap_or(i64::MAX - 1)
}

pub fn planned_group(lesson_id: i64) -> Option<usize> {
    usize::try_from(-1 - lesson_id).ok()
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    (1.0 - cosine(a, b)) as f32
}

fn nearest<T>(mut found: Vec<T>, distance: impl Fn(&T) -> f32) -> Vec<T> {
    found.retain(|entry| distance(entry) <= MAX_DISTANCE);
    found.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    found.truncate(usize::try_from(NEAREST).unwrap_or(usize::MAX));
    found
}

impl Group {
    fn take(&mut self, mut finds: Vec<ReadFind>, no_project: i64) {
        let projects: Vec<i64> = finds.iter().map(|find| find.project_id).collect();
        let shared = self.lesson.is_shared_with(&projects, no_project);
        self.becomes_shared |= shared && !self.lesson.shared;
        self.shared = shared;
        self.lesson.shared = shared;
        self.lesson.backed_by.extend(projects);
        self.finds.append(&mut finds);
    }

    fn is_planned(&self) -> bool {
        self.outcome == Outcome::NewLesson
    }
}

impl Groups {
    pub fn new(no_project: i64) -> Self {
        Self {
            no_project,
            ..Self::default()
        }
    }

    pub fn near(&self, find: &ReadFind, stored: Vec<NearLesson>) -> Near {
        let waiting = self
            .waiting
            .iter()
            .filter(|waiting| waiting.session_id != find.session_id)
            .map(|waiting| NearFind {
                turn_id: waiting.turn_id,
                project_id: waiting.project_id,
                rule: waiting.rule.clone(),
                left_out: waiting.reason.clone(),
                distance: distance(&waiting.embedding, &find.embedding),
            })
            .collect();
        let planned = self
            .groups
            .iter()
            .filter(|group| group.is_planned())
            .map(|group| NearLesson {
                distance: distance(&group.embedding, &find.embedding),
                ..group.lesson.clone()
            });
        let lessons = stored
            .into_iter()
            .map(|lesson| self.as_backed_here(lesson))
            .chain(planned)
            .collect();
        Near {
            finds: nearest(waiting, |find: &NearFind| find.distance),
            lessons: nearest(lessons, |lesson: &NearLesson| lesson.distance),
        }
    }

    fn as_backed_here(&self, lesson: NearLesson) -> NearLesson {
        let known = self
            .groups
            .iter()
            .find(|group| group.lesson.lesson_id == lesson.lesson_id);
        match known {
            Some(group) => NearLesson {
                distance: lesson.distance,
                ..group.lesson.clone()
            },
            None => lesson,
        }
    }

    pub fn take(&mut self, find: ReadFind, decision: Decision, near: &Near, embedding: Vec<f32>) {
        match decision {
            Decision::Wait => self.waiting.push(find),
            Decision::Evidence { lesson_id, finds } => {
                let finds = self.with_waiting(find, &finds);
                self.back(lesson_id, near, finds);
            }
            Decision::NewLesson { rule, finds } => {
                let projects = near.projects_behind(find.project_id, &finds);
                let finds = self.with_waiting(find, &finds);
                self.plan(rule, projects, finds, embedding);
            }
        }
    }

    fn with_waiting(&mut self, find: ReadFind, turn_ids: &[i64]) -> Vec<ReadFind> {
        let (mut finds, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition::<Vec<_>, _>(|waiting| turn_ids.contains(&waiting.turn_id));
        self.waiting = waiting;
        finds.push(find);
        finds
    }

    fn back(&mut self, lesson_id: i64, near: &Near, finds: Vec<ReadFind>) {
        let known = self
            .groups
            .iter()
            .position(|group| group.lesson.lesson_id == lesson_id);
        if known.is_none()
            && let Some(lesson) = near.lesson(lesson_id)
        {
            self.groups.push(Group {
                outcome: Outcome::EvidenceFor { lesson_id },
                text: lesson.text.clone(),
                project_id: lesson.project_id,
                shared: lesson.shared,
                becomes_shared: false,
                finds: Vec::new(),
                lesson: lesson.clone(),
                embedding: Vec::new(),
            });
        }
        let no_project = self.no_project;
        let index = known.unwrap_or(self.groups.len().saturating_sub(1));
        if let Some(group) = self.groups.get_mut(index) {
            group.take(finds, no_project);
        }
    }

    fn plan(
        &mut self,
        text: String,
        projects: Vec<i64>,
        finds: Vec<ReadFind>,
        embedding: Vec<f32>,
    ) {
        let reach = Reach::of(&projects, self.no_project);
        self.groups.push(Group {
            outcome: Outcome::NewLesson,
            text: text.clone(),
            project_id: reach.project_id,
            shared: reach.shared,
            becomes_shared: false,
            finds,
            lesson: NearLesson {
                lesson_id: planned_id(self.groups.len()),
                text,
                project_id: reach.project_id,
                backed_by: projects,
                shared: reach.shared,
                by_mike: true,
                distance: 0.0,
            },
            embedding,
        });
    }
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod tests;
