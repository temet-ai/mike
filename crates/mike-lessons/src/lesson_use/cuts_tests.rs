use super::super::cuts_tests_support::{Row, Verdict, many, scored};
use super::*;

fn told_apart(families: i64) -> Vec<Row> {
    let mut rows = many(families, Verdict::Used, 1.0, |n| 0.5 + 0.001 * n as f64);
    rows.extend(many(300, Verdict::NotApplicable, 1.0, |n| 0.002 * n as f64));
    rows
}

#[test]
fn a_cut_that_loses_nothing_that_applies_and_spares_the_rest_is_proven() {
    let rows = told_apart(200);
    let rows = scored(&rows);
    let below = cheapest_hold(&rows);
    assert!(
        below.is_some_and(|below| (0.44..0.46).contains(&below)),
        "nearly all it could spare, with room below the ones that apply: {below:?}"
    );
    let check = check_hold(&rows, below);
    assert_eq!(check.proof, Proof::Proven, "{check:?}");
    assert!(check.lost.is_some_and(|lost| lost.high <= LOSS_ALLOWED));
}

#[test]
fn a_cut_from_another_week_that_now_loses_applying_lessons_is_not_proven() {
    let rows = told_apart(200);
    assert_eq!(
        check_hold(&scored(&rows), Some(0.6)).proof,
        Proof::LosesTooMuch
    );
    assert_eq!(
        check_hold(&scored(&rows), Some(0.02)).proof,
        Proof::SparesTooLittle
    );
}

#[test]
fn too_few_families_where_a_lesson_applied_prove_nothing() {
    let few = told_apart(74);
    assert_eq!(
        check_hold(&scored(&few), Some(0.4)).proof,
        Proof::TooFewAppliedFamilies
    );
    let too_few_to_choose = told_apart(14);
    assert_eq!(cheapest_hold(&scored(&too_few_to_choose)), None);
    assert_eq!(check_hold(&scored(&few), None).proof, Proof::NoCut);
}

#[test]
fn an_applying_lesson_that_only_a_draw_sent_weighs_as_many_as_it_stands_for() {
    let mut rows = told_apart(200);
    rows.extend(
        many(3, Verdict::Used, 0.05, |_| 0.1)
            .into_iter()
            .map(|mut row| {
                row.example.family_id += 50_000;
                row
            }),
    );
    let check = check_hold(&scored(&rows), Some(0.4));
    assert!(
        check
            .lost
            .is_some_and(|lost| (lost.value - 60.0 / 260.0).abs() < 1e-9)
    );
    assert_eq!(check.proof, Proof::LosesTooMuch);
}

#[test]
fn an_applying_lesson_is_not_given_up_to_spare_fewer_than_ten_others() {
    let cut_with = |between: i64| {
        let mut rows = many(200, Verdict::Used, 1.0, |n| if n == 0 { 0.1 } else { 0.9 });
        rows.extend(many(8, Verdict::NotApplicable, 1.0, |_| 0.05));
        rows.extend(many(between, Verdict::NotApplicable, 1.0, |_| 0.2));
        cheapest_hold(&scored(&rows)).unwrap_or_default()
    };
    assert!((cut_with(9) - 0.075).abs() < 1e-9, "between 0.05 and 0.1");
    assert!((cut_with(30) - 0.55).abs() < 1e-9, "between 0.2 and 0.9");
}

#[test]
fn a_cut_that_loses_lessons_known_to_be_used_is_not_proven_whatever_else_it_loses() {
    let mut rows = many(400, Verdict::Applied, 1.0, |_| 0.9);
    rows.extend(many(300, Verdict::NotApplicable, 1.0, |_| 0.1));
    rows.extend(many(
        120,
        Verdict::Used,
        1.0,
        |n| if n < 8 { 0.1 } else { 0.9 },
    ));
    let check = check_hold(&scored(&rows), Some(0.5));
    assert!(
        check.lost.is_some_and(|lost| lost.high <= LOSS_ALLOWED),
        "{check:?}"
    );
    assert_eq!(check.proof, Proof::LosesUsedLessons);
    assert_eq!(check.used_families, 120);
}

#[test]
fn a_hold_is_not_proven_while_too_few_used_lessons_are_known() {
    let with_used = |used: i64| {
        let mut rows = many(200, Verdict::Applied, 1.0, |_| 0.9);
        rows.extend(many(300, Verdict::NotApplicable, 1.0, |_| 0.1));
        rows.extend(many(used, Verdict::Used, 1.0, |_| 0.9));
        let check = check_hold(&scored(&rows), Some(0.5));
        (check.proof, check.used_families, check.used_families_wanted)
    };
    assert_eq!(with_used(0), (Proof::TooFewUsedFamilies, 0, 75));
    assert_eq!(with_used(74), (Proof::TooFewUsedFamilies, 74, 75));
    assert_eq!(with_used(75), (Proof::Proven, 75, 75));
}

#[test]
fn a_lesson_the_model_does_not_decide_about_is_neither_held_nor_kept() {
    let rows = told_apart(120);
    let mut scored = scored(&rows);
    let below = cheapest_hold(&scored);
    assert!(below.is_some());
    assert_eq!(check_hold(&scored, below).proof, Proof::Proven);
    for row in &mut scored {
        row.decided = false;
    }
    let left_alone = check_hold(&scored, below);
    assert_eq!(left_alone.lost.map(|lost| lost.value), Some(0.0));
    assert_eq!(left_alone.spared.map(|spared| spared.value), Some(0.0));
    assert_eq!(left_alone.proof, Proof::SparesTooLittle);
    assert_eq!(cheapest_hold(&scored), None);
}

#[test]
fn a_cut_answers_for_the_applying_lessons_that_stayed_back_too() {
    let mut rows = told_apart(200);
    let stayed_back = many(30, Verdict::Applied, 1.0, |_| 0.1);
    rows.extend(stayed_back.into_iter().map(|mut row| {
        row.example.family_id += 50_000;
        row.example.kept_back = true;
        row
    }));
    let check = check_hold(&scored(&rows), Some(0.4));
    assert_eq!(check.proof, Proof::LosesTooMuch, "{check:?}");
    assert_eq!((check.applied_families, check.used_families), (230, 200));
}
