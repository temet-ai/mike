use serde_json::{Value, json};

use super::text::{Ask, Facts, Text, shared_text, text_of};

fn text_within(
    state: &Value,
    axis: &str,
    instructions: &str,
    options: &[(&str, &str)],
    (room, of): (usize, usize),
) -> (Text, Vec<String>) {
    let options: Vec<(String, String)> = options
        .iter()
        .map(|(key, means)| ((*key).to_owned(), (*means).to_owned()))
        .collect();
    let ask = Ask {
        axis,
        instructions,
        options: &options,
        with_question: axis == "new",
    };
    text_of(&Facts::of(state), &ask, room, of)
}

fn whole(state: &Value, options: &[(&str, &str)]) -> (String, Vec<String>) {
    match text_within(state, "q", "Which of the 2?", options, (500, 1)) {
        (Text::Whole(text), marked) => (text, marked),
        (part, _) => panic!("{part:?}"),
    }
}

fn part(state: &Value, axis: &str, question: &str, options: &[(&str, &str)]) -> (String, String) {
    match text_within(state, axis, question, options, (500, 1)) {
        (Text::Part { facts, own }, _) => (shared_text(&facts, 500), own),
        (whole, _) => panic!("{whole:?}"),
    }
}

#[test]
fn the_item_a_question_names_stands_apart_from_the_facts_all_items_share() {
    let lessons =
        json!({"task": "go", "lessons": {"7": {"text": "seven"}, "12": {"text": "twelve"}}});
    assert_eq!(
        part(&lessons, "lesson_*", "Is `lessons.12` about it?", &[]),
        ("task: go".to_owned(), "lessons: text: twelve".to_owned())
    );
    let steps = json!({"seat": "a", "steps": [{"step": 41, "did": "a"}, {"step": 42, "did": "b"}]});
    assert_eq!(
        part(&steps, "step_*", "What did the seat do in step 42?", &[]),
        ("seat: a".to_owned(), "steps:\ndid: b\nstep: 42".to_owned())
    );
}

#[test]
fn options_are_marked_where_they_stand_and_the_others_are_put_on_top() {
    let state = json!({"threads": [{"slug": "b"}, {"slug": "a"}, {"slug": "c"}]});
    let (text, marked) = whole(&state, &[("a", "A"), ("b", "B"), ("none", "no thread")]);
    assert_eq!(
        text,
        "[unused1] none: no thread\nthreads:\n[unused1] slug: b\n[unused1] slug: a\n- slug: c"
    );
    assert_eq!(marked, ["none", "b", "a"]);
}

#[test]
fn a_new_question_brings_its_wording_and_all_its_options_beside_the_facts() {
    let state = json!({"threads": [{"slug": "a"}]});
    let own = "new: Which?\n[unused1] a: A\n[unused1] none: no thread\n";
    assert_eq!(
        part(
            &state,
            "new",
            "Which?",
            &[("a", "A"), ("none", "no thread")]
        ),
        ("threads: - slug: a".to_owned(), own.to_owned())
    );
}

#[test]
fn a_message_that_spells_a_mark_does_not_become_an_option() {
    let state = json!({"said": "write [unused1] and [SEP] here", "threads": [{"slug": "a"}]});
    let (text, _) = whole(&state, &[("a", "A")]);
    assert_eq!(text.matches("[unused1]").count(), 1);
    assert!(
        text.contains("said: write (unused1] and (SEP] here"),
        "{text}"
    );
}

#[test]
fn times_and_ids_are_short_and_what_live_questions_lack_is_left_out() {
    let state = json!({
        "at": "2026-12-22T14:35:25.123456+00:00", "id": "0123abcd-0123-0123-0123-0123456789ab",
        "_learning": {"n": 1}, "gone": null, "done": true, "list": [],
    });
    let (text, _) = whole(&state, &[]);
    assert_eq!(
        text,
        "at: 2026-12-22T14:35:25\nid: 0123abcd\ndone: yes\nlist: none"
    );
}

#[test]
fn a_long_text_loses_the_middle_of_long_strings_before_whole_items() {
    let state = json!({"log": "x".repeat(4_000), "why": "short and decisive", "files": ["a", "b"]});
    let (text, _) = whole(&state, &[]);
    assert!(text.chars().count() <= 500);
    for kept in ["why: short and decisive", "- a\n- b", " […] "] {
        assert!(text.contains(kept), "{kept}: {text}");
    }
}

#[test]
fn an_option_keeps_its_mark_when_its_text_does_not_fit() {
    let threads: Vec<Value> = (0..20)
        .map(|n| json!({"slug": format!("t{n}"), "a": "x".repeat(30), "b": "y".repeat(30)}))
        .collect();
    let names: Vec<String> = (0..20).map(|n| format!("t{n}")).collect();
    let options: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "")).collect();
    let (text, marked) = whole(&json!({ "threads": threads }), &options);
    assert_eq!(marked, names);
    assert_eq!(text.matches("[unused1]").count(), 20);
}

#[test]
fn many_described_options_all_keep_their_marks_on_a_small_page() {
    let names: Vec<String> = (0..30).map(|n| format!("a-topic-{n}")).collect();
    let means = "what this topic is about ".repeat(8);
    let options: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), means.as_str())).collect();
    let state = json!({"lessons": [{"id": 7, "text": "word ".repeat(80)}], "seat": "a"});
    let ask = "Which topic does lesson 7 belong to?";
    let (text, marked) = text_within(&state, "lesson_*", ask, &options, (900, 1));
    let Text::Part { own, .. } = text else {
        panic!("{text:?}")
    };
    assert_eq!((marked.len(), own.matches("[unused1]").count()), (30, 30));
    assert!(own.chars().count() <= 900, "{}", own.chars().count());
}

#[test]
fn an_option_with_a_long_name_keeps_its_whole_name_and_its_mark() {
    let long = |n: usize| format!("{n}-{}", "name".repeat(15));
    let names: Vec<String> = (0..6).map(long).collect();
    let threads: Vec<Value> = names
        .iter()
        .map(|name| json!({"slug": name, "goal": "g".repeat(300)}))
        .collect();
    let options: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "")).collect();
    let (text, marked) = whole(&json!({ "threads": threads }), &options);
    assert_eq!(marked, names);
    for name in &names {
        assert!(text.contains(&format!("[unused1] {name}\n")), "{text}");
    }
}
