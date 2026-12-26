use serde_json::json;

use super::*;

fn placed(reference: &str, rerank_score: Option<f64>, text: Option<&str>) -> Placed {
    Placed {
        reference: reference.to_owned(),
        score: Some(0.02),
        rerank_score,
        text: text.map(str::to_owned),
    }
}

#[test]
fn a_logged_result_and_the_answer_it_was_logged_from_read_the_same() {
    let logged = json!({ "reference": "lesson:a", "score": 0.02, "rerank_score": 1.5, "shown": "cache rules" });
    let answered = json!({ "reference": "lesson:a", "rank": 0.02, "rerank_score": 1.5, "excerpt": "cache rules" });
    assert_eq!(Placed::of_logged(&logged), Placed::of_answer(&answered));
    assert_eq!(Placed::of_logged(&json!({ "score": 1.0 })), None);
}

#[test]
fn each_place_has_its_scores_its_kind_and_what_it_shares_with_the_query() {
    let numbers = of_the_order(
        "cache rules",
        &[
            placed("artifact:4", Some(0.4), Some("a note about something else")),
            placed("lesson:a", None, Some("the cache rules in force")),
        ],
    );
    assert_eq!(numbers["opt/result_1/first"], 1.0);
    assert_eq!(numbers["opt/result_1/kind_artifact"], 1.0);
    assert_eq!(numbers["opt/result_2/said"], 1.0);
    assert_eq!(numbers["opt/result_2/missing:rerank"], 1.0);
    assert!(numbers["opt/result_2/kind_artifact"].is_null());
}

#[test]
fn only_the_results_that_were_shown_count_as_offered() {
    let many = (0..15)
        .map(|n| placed(&format!("turn:{n}"), None, None))
        .collect();
    assert_eq!(exposed(many).len(), SHOWN_RESULTS);
}

#[test]
fn a_result_without_a_turn_score_says_so() {
    let numbers = of_result(
        "cache rules",
        None,
        Graded {
            position: 2,
            text: "cache rules",
            query_score: Some(1.5),
            turn_score: None,
        },
    );
    assert_eq!(numbers["place"], 0.5);
    assert_eq!(numbers["query_said"], 1.0);
    assert_eq!(numbers["missing:turn_score"], 1.0);
    assert_eq!(numbers["missing:query_score"], 0.0);
}
