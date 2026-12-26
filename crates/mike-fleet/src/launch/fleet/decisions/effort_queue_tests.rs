use super::*;

fn steps(ids: impl IntoIterator<Item = i64>) -> Vec<Unlabelled> {
    ids.into_iter()
        .map(|id| Unlabelled {
            request_id: id,
            seat: "a".into(),
            trigger: "tool_result".into(),
            text: String::new(),
            tools: String::new(),
            response: String::new(),
            ..Unlabelled::default()
        })
        .collect()
}

fn picked(queue: &Queue, ids: impl IntoIterator<Item = i64>, max_tries: u32) -> Vec<i64> {
    queue
        .pick(steps(ids), max_tries)
        .iter()
        .map(|step| step.request_id)
        .collect()
}

#[test]
fn pick_untried_steps_go_together_and_tried_ones_alone_behind_them() {
    let mut queue = Queue::default();
    let now = Instant::now();
    assert_eq!(
        picked(&queue, 1..=10, MAX_TRIES),
        (1..=8).collect::<Vec<_>>()
    );
    queue.settle(Reply::Unanswered, &[], &[1, 2], now);
    assert_eq!(picked(&queue, 1..=4, MAX_TRIES), [3, 4]);
    queue.settle(Reply::Answered, &[3, 4], &[], now);
    assert_eq!(picked(&queue, 1..=2, MAX_TRIES), [1]);
    queue.settle(Reply::Unanswered, &[], &[1], now);
    assert_eq!(picked(&queue, 1..=2, MAX_TRIES), [2]);
}

#[test]
fn pick_a_step_that_used_up_its_tries_is_left_until_the_last_pass() {
    let mut queue = Queue::default();
    for _ in 0..MAX_TRIES {
        queue.settle(Reply::Unanswered, &[], &[1], Instant::now());
    }
    assert!(picked(&queue, [1], MAX_TRIES).is_empty());
    assert_eq!(picked(&queue, [1], MAX_TRIES + 1), [1]);
    assert_eq!(queue.rows_to_read(), 9);
}

#[test]
fn settle_after_an_outage_asks_one_step_until_an_answer_comes_back() {
    let mut queue = Queue::default();
    let now = Instant::now();
    queue.settle(Reply::Outage, &[], &[], now);
    assert_eq!(picked(&queue, 1..=4, MAX_TRIES), [1]);
    assert!(!queue.due(now + LABEL_EVERY));
    assert!(queue.due(now + RETRY_AFTER_OUTAGE));
    queue.settle(Reply::Answered, &[1], &[], now);
    assert_eq!(picked(&queue, 2..=4, MAX_TRIES), [2, 3, 4]);
    assert!(queue.due(now + LABEL_EVERY));
}
