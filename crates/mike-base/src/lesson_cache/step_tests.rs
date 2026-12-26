use super::*;
use crate::lesson_cache::relevance::VectorsKey;
use crate::lesson_cache::{ChangeMark, LessonSnapshot};

const MODEL: &str = "http://embedder:model";
const STEP: &str = "Editing db/migrations/002.sql";

async fn near(vectors: &[[f32; 2]], limit: usize, words: &str) -> (Vec<(i64, u32)>, usize, usize) {
    let texts = vectors
        .iter()
        .enumerate()
        .map(|(at, _)| ("correction".to_owned(), format!("rule {at}")))
        .collect();
    let snapshot = LessonSnapshot::from_pairs([(1, texts)]);
    let lessons: Vec<&InjectableLesson> = snapshot.for_project(Some(1)).iter().collect();
    let cache = LessonRelevance::default();
    let documents = lessons
        .iter()
        .zip(vectors)
        .map(|(lesson, vector)| (lesson.id, vector.to_vec()))
        .collect();
    let key = VectorsKey {
        model_name: MODEL.to_owned(),
        fingerprint: ChangeMark::default(),
        eligible: lessons.iter().map(|lesson| lesson.id).collect(),
    };
    cache.take_pending(MODEL, Some((key, documents))).await;
    let Some((key, _)) = cache.query_to_embed(STEP).await else {
        panic!("the step is new");
    };
    cache.cache_query(MODEL, MODEL, key, vec![1.0, 0.0]).await;
    let ask = StepAsk {
        session: "near-step",
        words,
        audience: &SessionAudience::Operator,
        limit,
    };
    let found = cache.near_step(&lessons, &ask, &Repeats::new()).await;
    assert!(
        found
            .near
            .iter()
            .all(|one| one.choice.rule == ChosenBy::Step)
    );
    let near = found
        .near
        .iter()
        .map(|one| (one.lesson.id, one.choice.fan.unwrap_or_default()))
        .collect();
    (near, found.below_floor, found.over_budget)
}

#[tokio::test]
async fn the_lessons_nearest_to_a_step_come_first_and_weak_ones_stay_out() {
    let vectors = [[0.6, 0.8], [1.0, 0.0], [0.4, 0.9], [0.5, 0.5]];
    let (all, below, over) = near(&vectors, 3, STEP).await;
    assert_eq!(all, [(2, 3), (4, 3), (1, 3)]);
    assert_eq!((below, over), (1, 0));
    let (first, _, over) = near(&vectors, 1, STEP).await;
    assert_eq!((first, over), (vec![(2, 3)], 2));
}

#[tokio::test]
async fn a_step_whose_meaning_is_not_known_brings_up_nothing() {
    let (none, below, _) = near(&[[1.0, 0.0]], 3, "Reading README.md").await;
    assert_eq!((none, below), (Vec::new(), 0));
}
