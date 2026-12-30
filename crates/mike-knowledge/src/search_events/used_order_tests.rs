use super::*;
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

fn given(shares: &[(&str, f64)]) -> Chances {
    shares
        .iter()
        .map(|(option, share)| ((*option).to_owned(), *share))
        .collect()
}

#[test]
fn the_likeliest_to_be_used_comes_first_and_nothing_is_lost() {
    let by = given(&[("result_1", 0.2), ("result_3", 0.6), ("result_4", 0.2)]);
    let order = likeliest_first(&by, 5);
    assert_eq!(order, [2, 0, 3, 1, 4]);
    let shown = reordered(page(6), &order);
    let references: Vec<&str> = shown
        .iter()
        .filter_map(|item| item["reference"].as_str())
        .collect();
    assert_eq!(
        references,
        ["turn:3", "turn:1", "turn:4", "turn:2", "turn:5", "turn:6"]
    );
}

#[test]
fn an_option_with_no_chance_at_all_stands_before_one_the_model_left_out() {
    let by = given(&[("result_2", 0.0), ("result_3", 1.0)]);
    assert_eq!(likeliest_first(&by, 3), [2, 1, 0]);
}

#[test]
fn with_the_decisions_off_nothing_is_asked() {
    assert!(search_of(None, ("cache rules", None), &page(3)).is_none());
}

#[test]
fn only_an_answer_with_chances_gives_an_order() {
    let answered = |probabilities: Chances| {
        let answer = Answer::Choice {
            choice: "result_2".to_owned(),
            probabilities,
            confidence: None,
        };
        Asked::answered(BTreeMap::from([(AXIS.to_owned(), answer)]))
    };
    let by = given(&[("result_2", 0.9)]);
    assert_eq!(chances(&answered(by.clone())), Some(&by));
    assert_eq!(chances(&answered(Chances::new())), None);
    assert_eq!(chances(&Asked::failed_with("LLM request timed out")), None);
}
