use super::*;

fn id(item: &i64) -> i64 {
    *item
}

#[test]
fn asked_last_puts_items_without_an_answer_behind_the_others() {
    let earlier = Unanswered::after(&[(1, 4), (2, 1)]);
    assert_eq!(
        earlier.asked_last(vec![1, 2, 3, 4], id, 10),
        vec![3, 4, 2, 1]
    );
}

#[test]
fn asked_last_with_more_items_than_the_batch_keeps_the_ones_never_asked() {
    let earlier = Unanswered::after(&[(1, 1), (2, 1)]);
    assert_eq!(earlier.room_for(2), 4);
    assert_eq!(earlier.asked_last(vec![1, 2, 3, 4], id, 2), vec![3, 4]);
}

#[test]
fn unanswered_without_failed_calls_changes_nothing() {
    let earlier = Unanswered::default();
    assert_eq!(earlier.room_for(64), 64);
    assert_eq!(earlier.tries(7), 0);
    assert_eq!(earlier.asked_last(vec![3, 1, 2], id, 64), vec![3, 1, 2]);
}
