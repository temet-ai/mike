use super::super::cuts_tests_support::{Verdict, example};
use super::super::examples::Place;
use super::*;

#[test]
fn cases_of_one_prompt_stay_together_and_in_order() {
    let mut rows: Vec<Example> = (0..5).map(|n| example(n, Verdict::Used, 1.0)).collect();
    for (row, (session, request)) in rows
        .iter_mut()
        .zip([(1, 7), (1, 8), (1, 7), (2, 7), (1, 8)])
    {
        (row.session_id, row.request_id) = (session, request);
    }
    let found: Vec<Vec<i64>> = by_prompt(&rows)
        .into_iter()
        .map(|prompt| prompt.into_iter().map(|row| row.item_id).collect())
        .collect();
    assert_eq!(found, [vec![0, 2], vec![1, 4], vec![3]]);
}

#[test]
fn the_best_first_get_the_room_and_the_one_at_its_edge_gets_what_is_left() {
    let wanted = [(1.0, 40.0), (1.0, 40.0), (1.0, 40.0)];
    assert_eq!(within(100.0, &wanted), [1.0, 1.0, 0.5]);
    assert_eq!(within(0.0, &wanted), [0.0, 0.0, 0.0]);
    assert_eq!(within(500.0, &[(0.5, 100.0), (0.0, 10.0)]), [0.5, 0.0]);
}

#[test]
fn a_whole_lesson_goes_in_or_not_and_a_shorter_one_after_it_still_can() {
    let wanted = [(true, 60), (true, 50), (false, 10), (true, 40)];
    assert_eq!(whole_within(100, &wanted), [true, false, false, true]);
    assert_eq!(whole_within(99, &wanted), [true, false, false, false]);
    assert_eq!(whole_within(0, &[(true, 1)]), [false]);
}

#[test]
fn the_callers_order_is_situation_then_match_and_ties_go_by_the_lesson() {
    let place = |by_situation, by_match| Place {
        by_situation,
        by_match,
    };
    let places = [
        place(None, Some(0.9)),
        place(None, Some(0.7)),
        place(Some(0.1), Some(0.2)),
        place(Some(0.4), Some(0.1)),
        place(None, None),
        place(None, Some(0.7)),
    ];
    let mut rows: Vec<Example> = (0..6).map(|n| example(n, Verdict::Used, 1.0)).collect();
    for (row, place) in rows.iter_mut().zip(places) {
        (row.place, row.lesson_id) = (place, 100 - row.item_id);
    }
    let prompt: Vec<&Example> = rows.iter().collect();
    let order: Vec<i64> = in_the_callers_order(&prompt)
        .iter()
        .map(|row| row.item_id)
        .collect();
    assert_eq!(order, [3, 2, 0, 5, 1, 4]);
}
