use super::super::cuts_tests_support::{Verdict, example};
use super::super::examples::Place;
use super::*;
use crate::lesson_cache::selection_model::{Cut, Cuts, Keep, KeepBar, Priors};

const A_GOOD_MATCH: f64 = 1.0;

fn told_by_the_match(cut: Cut) -> SelectionModel {
    let cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    let mut model = SelectionModel::share_of_each_lesson(None, Priors::EVEN);
    model.kind = crate::lesson_cache::ModelKind::AllInputs;
    for (weight, name) in model.applicable.iter_mut().zip(&model.features) {
        *weight = match name.as_str() {
            "one" => -3.0,
            "words_match" => 6.0,
            _ => 0.0,
        };
    }
    model.cuts = cuts;
    model
}

fn holds() -> SelectionModel {
    told_by_the_match(Cut {
        hold_below: Some(0.5),
        keep: None,
    })
}

fn case(session: i64, verdict: Verdict, matched: f64, chars: u32) -> Example {
    let mut row = example(session * 10 + verdict as i64, verdict, 1.0);
    (row.session_id, row.family_id, row.request_id) = (session, session, session);
    row.inputs.words_match = matched;
    row.inputs.chars = chars;
    row
}

fn prompts(count: i64, beside_matches: f64) -> Vec<Example> {
    (0..count)
        .flat_map(|session| {
            [
                case(session, Verdict::Used, A_GOOD_MATCH, 100),
                case(session, Verdict::NotApplicable, beside_matches, 300),
            ]
        })
        .collect()
}

#[test]
fn a_hold_that_spares_only_text_beside_the_work_gives_more_used_lessons_for_the_same_text() {
    let found = at_equal_text(&holds(), &prompts(40, 0.0));
    assert_eq!(
        (found.prompts, found.cases, found.used_families),
        (40, 80, 40)
    );
    assert_eq!(
        (found.uses_as_sent, found.uses_with_this),
        (Some(2.5), Some(10.0))
    );
    assert_eq!(found.why_not_proven(), None);
}

#[test]
fn a_policy_that_changes_nothing_or_knows_no_use_is_not_proven() {
    let unchanged = at_equal_text(&holds(), &prompts(40, A_GOOD_MATCH));
    assert!(
        unchanged
            .why_not_proven()
            .is_some_and(|why| why.contains("not surely"))
    );
    let mut unknown = prompts(200, 0.0);
    for row in &mut unknown {
        row.said.used = None;
    }
    let found = at_equal_text(&holds(), &unknown);
    assert_eq!((found.used_families, found.use_not_known), (0, 200));
    assert!(
        found
            .why_not_proven()
            .is_some_and(|why| why.contains("too little is known"))
    );
    let few = at_equal_text(&holds(), &prompts(29, 0.0));
    assert!(
        few.why_not_proven()
            .is_some_and(|why| why.contains("29 session families"))
    );
}

fn keeps() -> SelectionModel {
    told_by_the_match(Cut {
        hold_below: None,
        keep: Some(Keep {
            from: 0.5,
            bar: KeepBar::default(),
        }),
    })
}

fn sent_beside_a_held_one(held_first: bool, held_chars: u32) -> Vec<Example> {
    let place = |is_first: bool| Place {
        by_situation: None,
        by_match: Some(if is_first { 0.9 } else { 0.4 }),
    };
    let of_a_prompt = |session| {
        let mut sent = case(session, Verdict::NotApplicable, 0.0, 100);
        let mut held = case(session, Verdict::Used, A_GOOD_MATCH, held_chars);
        held.chance = 0.5;
        (sent.place, held.place) = (place(!held_first), place(held_first));
        [sent, held]
    };
    (0..40).flat_map(of_a_prompt).collect()
}

#[test]
fn a_kept_lesson_counts_only_where_the_whole_of_it_has_room_in_the_callers_order() {
    let first = at_equal_text(&keeps(), &sent_beside_a_held_one(true, 100));
    assert_eq!(
        (first.uses_as_sent, first.uses_with_this),
        (Some(0.0), Some(10.0))
    );
    assert_eq!(first.why_not_proven(), None);

    for no_room in [
        sent_beside_a_held_one(false, 100),
        sent_beside_a_held_one(true, 101),
    ] {
        let found = at_equal_text(&keeps(), &no_room);
        assert_eq!(found.uses_with_this, Some(0.0));
        assert!(
            found
                .estimate_with_parts_of_lessons
                .is_some_and(|parts| parts.low > 0.0),
            "a part of it would fit: {found:?}"
        );
        assert!(
            found
                .why_not_proven()
                .is_some_and(|why| why.contains("only when parts"))
        );
    }
}

#[test]
fn a_prompt_with_one_lesson_gives_room_only_if_that_lesson_was_sent() {
    let alone = |chance: f64, matched: f64| {
        let mut rows: Vec<Example> = (0..40)
            .map(|session| case(session, Verdict::Used, matched, 100))
            .collect();
        for row in &mut rows {
            row.chance = chance;
        }
        rows
    };
    let held = at_equal_text(&keeps(), &alone(0.5, A_GOOD_MATCH));
    assert_eq!((held.uses_as_sent, held.uses_with_this), (None, None));
    assert!(held.why_not_proven().is_some());
    let sent = at_equal_text(&keeps(), &alone(1.0, A_GOOD_MATCH));
    assert_eq!(sent.uses_as_sent, sent.uses_with_this);
    assert!(sent.why_not_proven().is_some(), "nothing changed");
    let given_up = at_equal_text(&holds(), &alone(1.0, 0.0));
    assert_eq!(given_up.uses_with_this, None);
    assert!(given_up.why_not_proven().is_some());
}

#[test]
fn what_came_of_a_lesson_never_decides_which_of_two_equal_ones_goes_in() {
    let with = |first: Verdict, second: Verdict| {
        let rows: Vec<Example> = (0..40)
            .flat_map(|session| {
                let mut sent = case(session, Verdict::NotApplicable, 0.0, 100);
                sent.place.by_match = Some(0.1);
                let held = [(first, 1), (second, 2)].map(|(verdict, lesson)| {
                    let mut held = case(session, verdict, A_GOOD_MATCH, 100);
                    (held.lesson_id, held.item_id) = (lesson, session * 10 + 5 + lesson);
                    (held.chance, held.place.by_match) = (0.5, Some(0.8));
                    held
                });
                [sent, held[0].clone(), held[1].clone()]
            })
            .collect();
        at_equal_text(&keeps(), &rows).uses_with_this
    };
    assert_eq!(with(Verdict::Used, Verdict::Ignored), Some(10.0));
    assert_eq!(with(Verdict::Ignored, Verdict::Used), Some(0.0));
}

#[test]
fn a_lesson_that_stayed_back_is_in_no_count_of_use_or_text() {
    let rows = sent_beside_a_held_one(true, 100);
    let mut with_one_that_stayed = rows.clone();
    with_one_that_stayed.extend(rows.iter().map(|row| {
        let mut stayed = row.clone();
        stayed.item_id = -row.item_id - 1;
        stayed.kept_back = true;
        stayed
    }));
    assert_eq!(
        at_equal_text(&keeps(), &with_one_that_stayed),
        at_equal_text(&keeps(), &rows)
    );
}
