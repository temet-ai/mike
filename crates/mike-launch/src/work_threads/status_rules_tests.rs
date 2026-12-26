use super::*;

fn latest(tldr: &str, next_up: &str, blockers: &str) -> Value {
    json!({"tldr": tldr, "next_up": next_up, "blockers": blockers, "open_questions": "None."})
}

#[test]
fn a_field_that_only_says_there_is_nothing_is_empty() {
    for text in [
        "",
        "  \n",
        "None",
        "- none.",
        "Nothing left",
        "No blockers",
        "N/A",
    ] {
        assert!(says_nothing(text), "{text}");
    }
    for text in ["Nobody has reviewed it", "Merge #12", "Notify the owner"] {
        assert!(!says_nothing(text), "{text}");
    }
}

#[test]
fn a_thread_with_work_or_a_blocker_left_is_not_finished() {
    assert_eq!(held_back(DONE, &latest("Shipped.", "", "none")), None);
    for (next_up, blockers) in [("Merge #12", ""), ("", "Waits for the review")] {
        let left = latest("Shipped.", next_up, blockers);
        assert_eq!(held_back(DONE, &left), Some(OBLIGATIONS_LEFT));
    }
}

#[test]
fn a_thread_is_parked_only_when_it_says_so() {
    let waiting = latest("Built.", "Waiting for the deploy", "");
    assert_eq!(
        held_back(PARKED_STATUS, &waiting),
        Some(NOT_SAID_TO_BE_PARKED)
    );
    let parked = latest("Parked until the new model is out.", "", "");
    assert_eq!(held_back(PARKED_STATUS, &parked), None);
}

#[test]
fn numbers_read_the_same_fields_the_question_shows() {
    let found = numbers(&json!({
        "tldr": "Merged and deployed.",
        "where_we_are": "Done.",
        "next_up": "Waiting for a review, then fix the test",
        "blockers": "none",
    }));
    assert_eq!(found["no_next_step"], 0.0);
    assert_eq!(found["no_blocker"], 1.0);
    assert_eq!(found["no_question"], 1.0);
    assert_eq!(found["done_words"], 0.75);
    assert_eq!(found["wait_words_in_next_step"], 0.25);
    assert_eq!(found["work_words_in_next_step"], 0.6);
}
