use super::*;
use crate::lesson_cache::LessonSnapshot;

fn numbers(kind: &str, text: &str, step: &Step) -> Value {
    let snapshot = LessonSnapshot::from_pairs([(1, vec![(kind.to_owned(), text.to_owned())])]);
    let seen = Seen {
        step,
        words: &step.words(),
        task: "ship the tide table",
    };
    let lesson = snapshot.for_project(Some(1)).first();
    lesson.map_or(Value::Null, |lesson| of_step(&seen, lesson, 0.5))
}

fn committed() -> Step {
    Step {
        did: vec!["commit"],
        files: vec!["src/tide.rs".to_owned()],
        checks: vec!["cargo test"],
        ..Step::default()
    }
}

#[test]
fn the_numbers_of_the_step_and_of_the_lesson_stand_side_by_side() {
    let of = numbers(
        "warning",
        "Before committing, run `scripts/lint`.",
        &committed(),
    );
    assert_eq!(of["did_commit"], 1);
    assert_eq!(of["did_push"], 0);
    assert_eq!(of["step_match"], 0.5);
    assert_eq!(of["names_the_work"], 1.0);
    assert_eq!(of["is_warning"], 1.0);
    assert_eq!(of["is_correction"], 0.0);
}

#[test]
fn a_lesson_that_names_other_work_shares_nothing_with_the_step() {
    let of = numbers("correction", "Keep posts short.", &committed());
    assert_eq!(of["names_the_work"], 0.0);
    assert_eq!(of["step_names_match"], 0.0);
    assert_eq!(of["step_words_match"], 0.0);
}

#[test]
fn a_file_the_step_touched_is_found_in_the_lesson_that_names_it() {
    let of = numbers(
        "correction",
        "Never edit `src/tide.rs` by hand.",
        &committed(),
    );
    assert_eq!(of["step_names_match"], 1.0);
    assert_eq!(of["task_names_match"], 0.0);
}

#[test]
fn a_word_that_only_begins_like_the_work_is_not_the_work() {
    assert!(is_form_of("committing", "commit"));
    assert!(is_form_of("pushes", "push"));
    assert!(!is_form_of("ready", "read"));
    assert!(!is_form_of("committee", "commit"));
}

#[test]
fn every_input_is_a_plain_number_that_a_fit_for_yes_or_no_can_read() {
    let of = numbers("correction", "Keep `a/b` short.", &committed());
    let named = of.as_object().cloned().unwrap_or_default();
    assert!(!named.is_empty());
    assert!(
        named
            .iter()
            .all(|(name, value)| value.is_number() && !name.contains('/'))
    );
}
