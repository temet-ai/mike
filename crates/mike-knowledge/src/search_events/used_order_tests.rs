use super::*;
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::example::options_in;

fn page(count: usize) -> Vec<Value> {
    (1..=count)
        .map(|n| json!({ "reference": format!("turn:{n}") }))
        .collect()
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
fn every_result_on_offer_has_its_numbers_as_an_option() {
    let placed: Vec<Placed> = page(10).iter().filter_map(Placed::of_answer).collect();
    let Question::Choice { criteria, .. } = question(&placed) else {
        panic!("expected a choice question");
    };
    let numbers = of_the_order("cache rules", &placed);
    let named = numbers.as_object().cloned().unwrap_or_default();
    assert!(options_in(named.keys()).into_iter().eq(criteria.keys()));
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

#[test]
fn with_the_decisions_off_nothing_is_noted() {
    let answer = json!({ "items": page(3) });
    assert!(as_shown(None, ("cache rules", None), &answer).is_none());
}

#[test]
fn the_first_result_of_the_search_is_the_answer() {
    let noted = effect();
    assert_eq!(noted.effective, Some(json!("result_1")));
    assert_eq!((noted.action.as_str(), noted.overridden_by), ("none", None));
    let given = in_the_order_of_the_search().answers.get(AXIS).cloned();
    assert!(matches!(given, Some(Answer::Choice { choice, .. }) if choice == "result_1"));
}
