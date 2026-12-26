use super::*;
use crate::lesson_cache::marks::LessonOutcome;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::selection_model::{
    Cut, Cuts, FEATURES, INPUTS, Keep, Priors, SelectionCall, SelectionModel, UseRecord,
};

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
        topic_only: None,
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

fn with_fit(fit: ActiveSelection, provable: &[i64]) -> LessonRelevance {
    let cache = LessonRelevance::default();
    cache.replace_model(Some(fit));
    cache.replace_provable(provable.iter().copied().collect());
    cache
}

fn left(selection: &Selection<'_>, at: LeftAt) -> Vec<i64> {
    selection
        .considered
        .iter()
        .filter(|one| one.left_at == at)
        .map(|one| one.placed.lesson.id)
        .collect()
}

fn by_words_match(hold_below: Option<f64>, keep_from: Option<f64>) -> ActiveSelection {
    let mut applicable = vec![0.0; INPUTS];
    let mut used = vec![0.0; INPUTS];
    for (at, name) in FEATURES.iter().enumerate() {
        match *name {
            "one" => (applicable[at], used[at]) = (-4.0, 20.0),
            "words_match" => applicable[at] = 8.0,
            _ => {}
        }
    }
    let cut = Cut {
        hold_below,
        keep: keep_from.map(|from| Keep {
            from,
            ..Keep::default()
        }),
    };
    let cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    ActiveSelection {
        fit_id: 7,
        learnt_until: chrono::DateTime::UNIX_EPOCH,
        model: SelectionModel::new(applicable, Some(used), Priors::EVEN, cuts),
    }
}

#[test]
fn without_a_fit_every_lesson_over_the_match_floor_is_left_to_be_asked_about() {
    let lessons = snapshot(&["cache invalidation", "cache invalidation order"]);
    let cache = LessonRelevance::default();
    let selection = select(&cache, &lessons, ask("no-fit", QUERY, 5));
    assert_eq!(ids(&selection), vec![1, 2]);
    assert_eq!((selection.unlikely, selection.best_probability), (0, None));
    let choice = chosen_choice("no-fit", 1);
    assert_eq!(choice.and_then(|choice| choice.selection), None);
    let inputs = choice.and_then(|choice| choice.inputs);
    assert!(inputs.is_some_and(|inputs| inputs.words_match > 0.99));
}

#[test]
fn a_fit_in_force_leaves_out_what_it_holds_and_keeps_the_order_of_the_rest() {
    let lessons = snapshot(&[
        "cache invalidation after moving a customer record between two teams",
        "cache invalidation",
        "cache invalidation order",
    ]);
    let cache = with_fit(by_words_match(Some(0.2), Some(0.9)), &[1, 2, 3]);
    let selection = select(&cache, &lessons, ask("fit", "cache invalidation", 5));
    assert_eq!(ids(&selection), vec![2, 3]);
    let held_or_below = [
        left(&selection, LeftAt::Unlikely),
        left(&selection, LeftAt::BelowFloor),
    ];
    assert_eq!(held_or_below.concat(), vec![1]);
    let made = |id| chosen_choice("fit", id).and_then(|choice| choice.selection);
    assert_eq!(made(2).map(|found| found.call), Some(SelectionCall::Keep));
    assert_eq!(made(3).map(|found| found.call), Some(SelectionCall::Ask));
    assert_eq!(made(2).map(|found| found.fit), Some(7));
    assert_eq!(
        selection.best_probability,
        made(2)
            .and_then(|found| found.useful)
            .map(|useful| useful as f32)
    );
}

#[test]
fn a_withdrawn_fit_returns_to_the_rule_at_the_next_prompt() {
    let lessons = snapshot(&["cache invalidation"]);
    let cache = with_fit(by_words_match(Some(1.0), None), &[1, 2, 3]);
    assert_eq!(cache.fit_in_force(), Some(7));
    let held = select(&cache, &lessons, ask("held-by-fit", QUERY, 5));
    assert_eq!((ids(&held).len(), held.unlikely), (0, 1));
    cache.replace_model(None);
    let asked = select(&cache, &lessons, ask("after-withdrawal", QUERY, 5));
    assert_eq!((ids(&asked), asked.unlikely), (vec![1], 0));
}

#[test]
fn a_lesson_offered_as_a_topic_line_is_not_held_by_the_fit() {
    let mut lessons = snapshot(&["cache invalidation"]);
    for lesson in lessons.by_project.values_mut().flatten() {
        lesson.topic = Some("caching".to_owned());
    }
    let cache = with_fit(by_words_match(Some(1.0), None), &[1, 2, 3]);
    let withheld = HashSet::from([1]);
    let as_topic = Ask {
        topic_only: Some(&withheld),
        ..ask("as-topic", QUERY, 5)
    };
    let selection = select(&cache, &lessons, as_topic);
    assert_eq!(
        (ids(&selection), selection.best_probability),
        (vec![1], None)
    );
    assert_eq!(
        ids(&select(&cache, &lessons, ask("as-text", QUERY, 5))),
        Vec::<i64>::new()
    );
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
        "estimate": { "probability": 0.2, "fan": 3, "by_words": false, "calibration": 3 },
    });
    let choice: crate::lesson_cache::Choice = serde_json::from_value(saved)?;
    assert_eq!((choice.selection, choice.inputs), (None, None));
    Ok(())
}

#[test]
fn a_fit_decides_nothing_about_a_lesson_that_can_only_show_one_answer() {
    let lessons = snapshot(&["cache invalidation", "cache invalidation order"]);
    let hold_all = by_words_match(Some(1.0), None);
    let cache = with_fit(hold_all, &[1]);
    let selection = select(&cache, &lessons, ask("one-sided", QUERY, 5));
    assert_eq!(ids(&selection), vec![2]);
    assert_eq!(left(&selection, LeftAt::Unlikely), vec![1]);
    let other = chosen_choice("one-sided", 2);
    assert_eq!(other.map(|choice| choice.selection), Some(None));
    assert!(other.is_some_and(|choice| choice.inputs.is_some()));
}

#[tokio::test]
async fn a_fit_on_trial_is_timed_in_a_prompt_and_changes_nothing() {
    use crate::lesson_cache::fit_cost::{FitCost, counted};
    use std::sync::Arc;

    let lessons = snapshot(&["cache invalidation", "cache invalidation order"]);
    let cache = LessonRelevance::default();
    cache.replace_provable([1, 2].into());
    cache.replace_candidate(Some(by_words_match(Some(1.0), None)));
    assert_eq!(
        (cache.fit_in_force(), cache.fit_on_trial()),
        (None, Some(7))
    );
    let cost = Arc::new(FitCost::default());
    let tried = counted(Arc::clone(&cost), async {
        let found = select(&cache, &lessons, ask("on-trial", QUERY, 5));
        (ids(&found), found.unlikely)
    })
    .await;
    assert_eq!(tried, (vec![1, 2], 0), "in force it would hold both");
    let chosen = chosen_choice("on-trial", 1);
    assert_eq!(chosen.and_then(|choice| choice.selection), None);
    assert_eq!(
        cost.read().map(|tried| (tried.fit, tried.settles)),
        Some((7, true)),
        "it holds both"
    );

    let outside = FitCost::default();
    select(&cache, &lessons, ask("outside", QUERY, 5));
    assert_eq!(outside.read(), None);
    cache.replace_candidate(None);
    let without = Arc::new(FitCost::default());
    counted(Arc::clone(&without), async {
        select(&cache, &lessons, ask("none-on-trial", QUERY, 5));
    })
    .await;
    assert_eq!(without.read(), None);
}

#[tokio::test]
async fn a_fit_in_force_is_timed_too_while_none_is_on_trial() {
    use crate::lesson_cache::fit_cost::{FitCost, counted};
    use std::sync::Arc;

    let lessons = snapshot(&["cache invalidation"]);
    let cache = with_fit(by_words_match(None, None), &[1]);
    let cost = Arc::new(FitCost::default());
    counted(Arc::clone(&cost), async {
        select(&cache, &lessons, ask("in-force-timed", QUERY, 5));
    })
    .await;
    assert_eq!(
        cost.read().map(|tried| (tried.fit, tried.settles)),
        Some((7, false)),
        "it has no opinion"
    );
}
