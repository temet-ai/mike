use super::*;
use crate::lesson_cache::marks::LessonOutcome;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::use_probability::{UseInputs, UseRecord, UseWeights};

const ONE_WORD_OF_MANY: &str = "why does the nightly solar report show wrong cache totals";

fn snapshot(texts: &[&str]) -> LessonSnapshot {
    let lessons = texts
        .iter()
        .map(|text| ("correction".to_owned(), (*text).to_owned()))
        .collect();
    LessonSnapshot::from_pairs([(1, lessons)])
}

fn select<'a>(
    cache: &LessonRelevance,
    lessons: &'a LessonSnapshot,
    (session, query): (&str, &str),
) -> Selection<'a> {
    let candidates: Vec<_> = lessons.for_project(Some(1)).iter().collect();
    cache.select_counted(
        &candidates,
        Ask {
            session,
            query,
            limit: 5,
            audience: SessionAudience::Operator,
            topic_only: None,
        },
    )
}

fn ids(selection: &Selection<'_>) -> Vec<i64> {
    selection.chosen.iter().map(|lesson| lesson.id).collect()
}

#[test]
fn request_with_only_weak_candidates_gets_no_lesson() {
    let lessons = snapshot(&[
        "Clear the cache after a rename",
        "Name branches after their issue",
        "Ask before a paid call",
        "Keep commits small",
    ]);
    let cache = LessonRelevance::default();
    let selection = select(&cache, &lessons, ("only-weak", ONE_WORD_OF_MANY));
    assert_eq!(ids(&selection), Vec::<i64>::new());
    assert_eq!((selection.below_floor, selection.unlikely), (3, 1));
    let floor = selection.floor;
    assert!(selection.best_score.is_some_and(|best| Some(best) >= floor));
    let best = selection.best_probability.map(f64::from);
    assert!(best.is_some_and(|best| best < UseCalibration::BUILT_IN.floor));
}

#[test]
fn strong_candidate_passes_and_relative_cut_limits_count() {
    let lessons = snapshot(&[
        "cache invalidation",
        "cache invalidation order",
        "invalidation of a certificate that a customer sent to the wrong team last week",
    ]);
    let cache = LessonRelevance::default();
    let selection = select(&cache, &lessons, ("strong", "cache invalidation"));
    assert_eq!(ids(&selection), vec![1, 2]);
    assert_eq!((selection.below_floor, selection.unlikely), (1, 0));
}

#[test]
fn request_with_an_empty_query_gets_no_lesson() {
    let lessons = snapshot(&["cache invalidation"]);
    let selection = select(&LessonRelevance::default(), &lessons, ("empty", ""));
    assert_eq!(ids(&selection), Vec::<i64>::new());
    assert_eq!((selection.below_floor, selection.floor), (1, None));
}

#[test]
fn probability_falls_as_fan_rises() {
    let inputs = |fan| UseInputs {
        score: 0.6,
        fan: Some(fan),
        ..UseInputs::default()
    };
    let found: Vec<f64> = [1, 2, 5, 40]
        .map(|fan| UseWeights::BUILT_IN.probability(&inputs(fan)))
        .to_vec();
    assert!(
        found.windows(2).all(|pair| pair[0] > pair[1]),
        "each larger fan lowers it: {found:?}"
    );
}

#[test]
fn chosen_lesson_remembers_the_fan_and_probability_the_floor_saw() {
    let lessons = snapshot(&["Reuse cargo results", "Reuse cargo caches", "Blue grounds"]);
    let cache = LessonRelevance::default();
    cache.replace_calibration(UseCalibration {
        id: Some(7),
        ..UseCalibration::BUILT_IN
    });
    let selection = select(&cache, &lessons, ("remembers", "reuse cargo"));
    assert_eq!(ids(&selection), vec![1, 2]);
    let estimate = chosen_choice("remembers", 1).and_then(|choice| choice.estimate);
    assert_eq!(estimate.map(|e| (e.fan, e.calibration)), Some((2, Some(7))));
    let probability = estimate.map(|e| e.probability as f32);
    assert_eq!(probability, selection.best_probability);
}

#[test]
fn adopted_floor_decides_what_passes() {
    let lessons = snapshot(&["cache invalidation"]);
    let cache = LessonRelevance::default();
    cache.replace_calibration(UseCalibration {
        id: Some(1),
        floor: 0.99,
        ..UseCalibration::BUILT_IN
    });
    let selection = select(&cache, &lessons, ("raised-floor", "cache invalidation"));
    assert_eq!((selection.chosen.len(), selection.unlikely), (0, 1));
}

#[tokio::test]
async fn lesson_often_not_applicable_is_less_likely_than_one_without_a_record() {
    let lessons = snapshot(&["Run cargo test alpha", "Run cargo test beta"]);
    let cache = LessonRelevance::default();
    cache
        .replace_outcomes(vec![LessonOutcome {
            lesson_id: 1,
            judged_all: 30,
            not_applicable: 30,
            ..LessonOutcome::default()
        }])
        .await;
    let selection = select(&cache, &lessons, ("not-applicable", "cargo test"));
    assert_eq!(selection.below_floor, 0);
    let probability = |lesson: i64| {
        chosen_choice("not-applicable", lesson)
            .and_then(|choice| choice.estimate)
            .map(|estimate| estimate.probability)
    };
    let (beside, unknown) = (probability(1), probability(2));
    assert!(
        beside.is_some() && beside < unknown,
        "{beside:?} {unknown:?}"
    );
}

#[test]
fn use_record_without_history_adds_nothing_to_the_probability() {
    let values = UseInputs::default().values();
    assert!(values[2].abs() < f64::EPSILON && values[3].abs() < f64::EPSILON);
    let ignored = UseRecord {
        judged: 12,
        applicable: 12,
        used: 0,
    };
    let inputs = UseInputs {
        record: ignored,
        ..UseInputs::default()
    };
    assert!(inputs.values()[2] < 0.0 && inputs.values()[3] > 0.0);
}

#[test]
fn only_lesson_of_a_project_passes_on_shared_words_without_an_embedder() {
    let lessons = snapshot(&["always use make targets"]);
    let query = "Always use make targets and do not touch sweep_at_startup";
    let selection = select(&LessonRelevance::default(), &lessons, ("one-lesson", query));
    assert_eq!(ids(&selection), vec![1]);
    let choice = chosen_choice("one-lesson", 1).and_then(|choice| choice.estimate);
    assert_eq!(choice.map(|e| e.by_words), Some(true));
}

#[tokio::test]
async fn score_from_vectors_is_not_marked_as_shared_words() {
    let lessons = snapshot(&["Reuse verification evidence"]);
    let cache = LessonRelevance::default();
    {
        let mut state = cache.state.lock().await;
        state
            .queries
            .insert(fingerprint("avoid duplicate checks"), vec![1.0, 0.0]);
        state.documents.insert(1, vec![1.0, 0.0]);
    }
    let selection = select(&cache, &lessons, ("by-meaning", "avoid duplicate checks"));
    assert_eq!(ids(&selection), vec![1]);
    let choice = chosen_choice("by-meaning", 1).and_then(|choice| choice.estimate);
    assert_eq!(choice.map(|e| e.by_words), Some(false));
}

#[test]
fn lesson_offered_as_a_topic_line_is_not_held_to_the_floor() {
    let mut lessons = snapshot(&["cache invalidation"]);
    for lesson in lessons.by_project.values_mut().flatten() {
        lesson.topic = Some("caching".to_owned());
    }
    let cache = LessonRelevance::default();
    cache.replace_calibration(UseCalibration {
        floor: 0.99,
        ..UseCalibration::BUILT_IN
    });
    let candidates: Vec<_> = lessons.for_project(Some(1)).iter().collect();
    let withheld = HashSet::from([1]);
    let chosen = |session, topic_only| {
        let ask = Ask {
            session,
            query: "cache invalidation",
            limit: 5,
            audience: SessionAudience::Operator,
            topic_only,
        };
        let selection = cache.select_counted(&candidates, ask);
        (selection.chosen.len(), selection.best_probability.is_some())
    };
    assert_eq!(chosen("as-text", None), (0, true));
    assert_eq!(chosen("as-topic", Some(&withheld)), (1, false));
}

#[test]
fn choice_saved_before_the_probability_still_reads() -> Result<(), serde_json::Error> {
    let saved = serde_json::json!({ "rule": "text", "situation": null });
    let choice: crate::lesson_cache::Choice = serde_json::from_value(saved)?;
    assert_eq!(choice.estimate, None);
    Ok(())
}
