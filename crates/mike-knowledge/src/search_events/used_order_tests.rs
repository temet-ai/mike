use super::*;
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::example::options_in;

fn page(count: usize) -> Vec<Value> {
    (1..=count)
        .map(|n| json!({ "reference": format!("turn:{n}") }))
        .collect()
}

fn references(page: &[Value]) -> Vec<&str> {
    page.iter()
        .filter_map(|item| item["reference"].as_str())
        .collect()
}

fn learned(decides: bool) -> Learned {
    let chances = BTreeMap::from([("result_1".to_owned(), 0.2), ("result_2".to_owned(), 0.8)]);
    Learned {
        answer: Answer::Choice {
            choice: "result_2".to_owned(),
            probabilities: chances.clone(),
            confidence: Some(0.8),
        },
        text: "result_2".to_owned(),
        confidence: 0.8,
        decides,
        set_aside_by: (!decides).then_some("not_sure_enough"),
        chances,
        artifact_id: 4,
        digest: "d".to_owned(),
    }
}

#[test]
fn the_likeliest_to_be_used_comes_first_and_nothing_is_lost() {
    let chances = BTreeMap::from([
        ("result_1".to_owned(), 0.2),
        ("result_2".to_owned(), 0.2),
        ("result_3".to_owned(), 0.6),
    ]);
    assert_eq!(
        references(&reordered(page(4), 3, &chances)),
        vec!["turn:3", "turn:1", "turn:2", "turn:4"]
    );
}

#[test]
fn with_the_decisions_off_the_order_stays_and_nothing_is_noted() {
    let mut answer = json!({ "items": page(3) });
    assert!(by_expected_use(None, ("cache rules", None), &mut answer).is_none());
    assert_eq!(answer, json!({ "items": page(3) }));
}

#[test]
fn the_order_changes_only_for_a_sure_model_at_a_point_that_applies() {
    let kept = |by: &Learned, applies| kept_because(Some(by), applies);
    assert_eq!(kept(&learned(true), true), None);
    assert_eq!(kept(&learned(false), true), Some("not_sure_enough"));
    assert_eq!(kept(&learned(true), false), Some("shadow"));
}

#[test]
fn an_order_that_was_kept_says_why_and_names_what_mike_put_first() {
    let search = Uuid::from_u128(5);
    let moved = effect(search, Some(&learned(true)), None);
    assert_eq!(moved.effective, Some(json!("result_2")));
    assert_eq!(moved.destination, Some(subject_key(search)));
    let kept = effect(search, Some(&learned(false)), Some("not_sure_enough"));
    assert_eq!(kept.effective, Some(json!("result_1")));
    assert_eq!((kept.action.as_str(), kept.destination), ("none", None));
}

#[test]
fn the_kept_facts_give_back_the_results_in_their_first_order() {
    let placed: Vec<Placed> = page(2).iter().filter_map(Placed::of_answer).collect();
    let facts = facts("cache rules", &placed);
    let again: Vec<Placed> = facts["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Placed::of_logged)
        .collect();
    assert_eq!(again, placed);
}

#[test]
fn every_result_on_offer_has_its_numbers_so_a_fitted_model_fits_the_question() {
    let placed: Vec<Placed> = page(10).iter().filter_map(Placed::of_answer).collect();
    let Question::Choice { criteria, .. } = question(&placed) else {
        panic!("expected a choice question");
    };
    let numbers = of_the_order("cache rules", &placed);
    let named = numbers.as_object().cloned().unwrap_or_default();
    assert!(options_in(named.keys()).into_iter().eq(criteria.keys()));
}

#[test]
fn without_a_model_the_first_result_of_the_search_is_the_answer_and_nothing_overruled_it() {
    for applies in [true, false] {
        assert_eq!(kept_because(None, applies), Some(SEARCH_ORDER));
    }
    let stayed = effect(Uuid::from_u128(5), None, Some(SEARCH_ORDER));
    assert_eq!(stayed.effective, Some(json!("result_1")));
    assert_eq!(
        (stayed.action.as_str(), stayed.overridden_by),
        ("none", None)
    );
    let by = in_the_order_of_the_search();
    let given = by.answers.get(AXIS).cloned();
    assert!(matches!(given, Some(Answer::Choice { choice, .. }) if choice == "result_1"));
}

#[test]
fn a_noted_order_says_who_searched_and_whose_text_it_shows() {
    let named = Behind {
        asked_in: Some(3),
        sources: vec![super::super::sources::source("turn", 40)],
    };
    let about = subject(Uuid::from_u128(5), named.clone());
    assert_eq!(about.session_id, Some(3));
    assert_eq!(about.trace.sources, named.sources);
}
