use super::*;
use crate::lesson_cache::marks::LessonOutcome;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::selection_inputs::UseRecord;

const QUERY: &str = "cache invalidation";

fn snapshot(texts: &[&str]) -> LessonSnapshot {
    let lessons = texts
        .iter()
        .map(|text| ("correction".to_owned(), (*text).to_owned()))
        .collect();
    LessonSnapshot::from_pairs([(1, lessons)])
}

fn ask<'q>(session: &'q str, query: &'q str, limit: usize) -> Ask<'q> {
    Ask {
        session,
        query,
        limit,
        audience: SessionAudience::Operator,
        program: false,
    }
}

fn select<'a>(cache: &LessonRelevance, lessons: &'a LessonSnapshot, ask: Ask<'_>) -> Selection<'a> {
    let candidates: Vec<_> = lessons.for_project(Some(1)).iter().collect();
    cache.select_counted(&candidates, ask)
}

fn ids(selection: &Selection<'_>) -> Vec<i64> {
    selection.chosen.iter().map(|lesson| lesson.id).collect()
}

fn left(selection: &Selection<'_>, at: LeftAt) -> Vec<i64> {
    selection
        .considered
        .iter()
        .filter(|one| one.left_at == at)
        .map(|one| one.placed.lesson.id)
        .collect()
}

#[test]
fn every_lesson_over_the_match_floor_is_chosen_with_what_mike_saw_of_it() {
    let lessons = snapshot(&["cache invalidation", "cache invalidation order"]);
    let cache = LessonRelevance::default();
    let selection = select(&cache, &lessons, ask("over-the-floor", QUERY, 5));
    assert_eq!(ids(&selection), vec![1, 2]);
    let choice = chosen_choice("over-the-floor", 1);
    let inputs = choice.and_then(|choice| choice.inputs);
    assert!(inputs.is_some_and(|inputs| inputs.words_match > 0.99));
}

#[test]
fn every_lesson_over_the_floor_and_the_nearest_below_it_are_reported_with_where_they_left() {
    let lessons = snapshot(&[
        "cache invalidation",
        "cache invalidation order",
        "invalidation of a certificate that a customer sent to the wrong team last week",
        "Ask before a paid call",
    ]);
    let selection = select(
        &LessonRelevance::default(),
        &lessons,
        ask("considered", QUERY, 1),
    );
    assert_eq!(left(&selection, LeftAt::Chosen), vec![1]);
    assert_eq!(left(&selection, LeftAt::OverBudget), vec![2]);
    assert_eq!(left(&selection, LeftAt::BelowFloor), vec![3, 4]);
    assert_eq!((selection.over_budget, selection.below_floor), (1, 2));
}

#[test]
fn request_with_an_empty_query_gets_no_lesson_and_considers_none() {
    let lessons = snapshot(&["cache invalidation"]);
    let selection = select(&LessonRelevance::default(), &lessons, ask("empty", "", 5));
    assert_eq!(ids(&selection), Vec::<i64>::new());
    assert_eq!((selection.below_floor, selection.floor), (1, None));
    assert!(selection.considered.is_empty());
}

#[tokio::test]
async fn inputs_hold_the_record_and_both_matches_when_vectors_are_there() {
    let lessons = snapshot(&["Reuse verification evidence"]);
    let cache = LessonRelevance::default();
    cache
        .replace_outcomes(vec![LessonOutcome {
            lesson_id: 1,
            judged: 4,
            used: 3,
            ignored: 0,
            judged_all: 6,
            ..LessonOutcome::default()
        }])
        .await;
    let query = "avoid duplicate checks";
    {
        let mut state = cache.state.lock().await;
        state.queries.insert(fingerprint(query), vec![1.0, 0.0]);
        state.documents.insert(1, vec![1.0, 0.0]);
        let now = StateNow::of(&[1.0, 0.0], &[vec![0.0, 1.0]]);
        state.states.note("vectors", fingerprint(query), now);
    }
    select(&cache, &lessons, ask("vectors", query, 5));
    let choice = chosen_choice("vectors", 1);
    let inputs = choice.and_then(|choice| choice.inputs).unwrap_or_default();
    let record = UseRecord {
        judged: 6,
        applicable: 4,
        told: 3,
        used: 3,
    };
    assert_eq!(inputs.record, record);
    let near = |found: Option<f64>, wanted: f64| found.is_some_and(|x| (x - wanted).abs() < 1e-6);
    assert!(near(inputs.prompt_match, 1.0), "{inputs:?}");
    assert!(near(inputs.recent_match, 0.5_f64.sqrt()), "{inputs:?}");
    assert_eq!(choice.and_then(|choice| choice.by_words), Some(false));
}

#[test]
fn choice_saved_by_an_earlier_mike_still_reads() -> Result<(), serde_json::Error> {
    let saved = serde_json::json!({
        "rule": "text",
        "situation": null,
        "selection": { "useful": 0.2, "applicable": 0.4, "call": "hold", "fit": 3 },
    });
    let choice: crate::lesson_cache::Choice = serde_json::from_value(saved)?;
    assert_eq!(choice.inputs, None);
    Ok(())
}
