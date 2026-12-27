use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::LessonCache;
use super::snapshot::{self, InjectableLesson, LessonSet, LessonSnapshot};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

struct Refreshed {
    lessons: Option<LessonSet>,
    persona_alias_map: HashMap<String, i64>,
    topic_withheld: Arc<HashSet<i64>>,
    shared_covered: Arc<HashSet<i64>>,
}

impl Refreshed {
    fn changes(&self, previous: &LessonSnapshot) -> bool {
        self.lessons.is_some()
            || self.persona_alias_map != previous.persona_alias_map
            || *self.topic_withheld != *previous.topic_withheld
            || *self.shared_covered != *previous.shared_covered
    }
}

pub async fn refresh_lesson_cache_inner(persist: &PersistHandle, cache: &LessonCache) -> bool {
    let previous = cache.load_full();
    let Ok(lessons) = snapshot::load_changed_lessons(persist, previous.lessons_fingerprint)
        .await
        .inspect_err(log_refresh_snapshot_failed)
    else {
        return false;
    };
    let persona_alias_map = match snapshot::load_persona_alias_map(persist).await {
        Ok(m) => m,
        Err(e) => {
            log_refresh_alias_map_failed(&e);
            previous.persona_alias_map.clone()
        }
    };
    let topic_withheld = match snapshot::load_topic_withheld(persist).await {
        Ok(ids) => Arc::new(ids),
        Err(e) => {
            log_refresh_topic_withheld_failed(&e);
            previous.topic_withheld.clone()
        }
    };
    let shared_covered = match persist.lessons().shared_lessons_covered_here().await {
        Ok(covered) => Arc::new(covered),
        Err(e) => {
            log_refresh_shared_covered_failed(&e);
            previous.shared_covered.clone()
        }
    };
    let refreshed = Refreshed {
        lessons,
        persona_alias_map,
        topic_withheld,
        shared_covered,
    };
    if !refreshed.changes(&previous) {
        return false;
    }
    let next = rebuild(&previous, refreshed);
    next.relevance
        .forget_history_of(&reworded(&previous, &next))
        .await;
    log_snapshot_refreshed(next.project_count());
    cache.store(Arc::new(next));
    true
}

fn reworded(previous: &LessonSnapshot, next: &LessonSnapshot) -> Vec<i64> {
    let lessons = previous.by_project.values().flatten();
    let before: HashMap<i64, i32> = lessons.map(|lesson| (lesson.id, lesson.revision)).collect();
    let lessons = next.by_project.values().flatten();
    lessons
        .filter(|lesson| {
            before
                .get(&lesson.id)
                .is_some_and(|revision| *revision != lesson.revision)
        })
        .map(|lesson| lesson.id)
        .collect()
}

fn rebuild(previous: &LessonSnapshot, refreshed: Refreshed) -> LessonSnapshot {
    let (by_project, by_agent, shared, repeats, lessons_fingerprint) = match refreshed.lessons {
        Some(set) => {
            let shared = shared_lessons(&set.by_project);
            (
                set.by_project,
                set.by_agent,
                shared,
                Arc::new(set.repeats),
                Some(set.fingerprint),
            )
        }
        None => (
            previous.by_project.clone(),
            previous.by_agent.clone(),
            previous.shared.clone(),
            previous.repeats.clone(),
            previous.lessons_fingerprint,
        ),
    };
    LessonSnapshot {
        model_guidance: previous.model_guidance.clone(),
        shared,
        relevance: previous.relevance.clone(),
        by_project,
        by_agent,
        persona_alias_map: refreshed.persona_alias_map,
        topic_withheld: refreshed.topic_withheld,
        shared_covered: refreshed.shared_covered,
        repeats,
        lessons_fingerprint,
        sessions_fingerprint: None,
    }
}

fn shared_lessons(by_project: &HashMap<i64, Vec<InjectableLesson>>) -> Vec<InjectableLesson> {
    by_project
        .values()
        .flatten()
        .filter(|lesson| {
            lesson
                .topic
                .as_deref()
                .is_some_and(|topic| topic.starts_with("shared:"))
        })
        .map(|lesson| {
            let mut shared = lesson.clone();
            shared.topic = None;
            shared
        })
        .collect()
}

fn log_refresh_topic_withheld_failed(e: &PersistError) {
    tracing::warn!(
        error = %e,
        "lesson_worker: topic-withheld lesson ids failed during snapshot rebuild — keeping previous set"
    );
}

fn log_refresh_shared_covered_failed(e: &PersistError) {
    tracing::warn!(
        error = %e,
        "lesson_worker: reading which shared lessons a loaded rule covers failed during snapshot rebuild — keeping previous set"
    );
}

fn log_refresh_snapshot_failed(e: &PersistError) {
    tracing::warn!(
        error = %e,
        "lesson_worker: failed to refresh injection snapshot — keeping previous snapshot"
    );
}

fn log_refresh_alias_map_failed(e: &PersistError) {
    tracing::warn!(
        error = %e,
        "lesson_worker: fetch_alias_map failed during snapshot rebuild — keeping previous alias map"
    );
}

fn log_snapshot_refreshed(project_count: usize) {
    tracing::debug!(project_count, "lesson_worker: injection snapshot refreshed");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lesson_with_other_words_is_reworded_and_a_new_or_unchanged_one_is_not() {
        let lessons = |texts: &[&str]| {
            let pairs = texts
                .iter()
                .map(|text| ("correction".to_owned(), (*text).to_owned()));
            LessonSnapshot::from_pairs([(1, pairs.collect())])
        };
        let before = lessons(&["run make fmt", "name the toggle"]);
        let mut after = lessons(&["run make fmt", "name the toggle", "quote paths"]);
        assert_eq!(reworded(&before, &after), Vec::<i64>::new());
        for lesson in after.by_project.values_mut().flatten() {
            lesson.revision += i32::from(lesson.id != 1);
        }
        assert_eq!(reworded(&before, &after), [2]);
    }
}
