use chrono::{Duration, Utc};

use super::WaitingLesson;
use super::progress::{Progress, refusal_delay, retry_delay, wait_delay};

fn lesson(id: i64, revision: i32) -> WaitingLesson {
    WaitingLesson {
        id,
        revision,
        text: "Run the check first".to_owned(),
        agent_id: None,
    }
}

fn secs(delays: impl Iterator<Item = Duration>) -> Vec<i64> {
    delays.map(|delay| delay.num_seconds()).collect()
}

#[test]
fn wait_delay_doubles_to_ten_minutes() {
    assert_eq!(
        secs([0, 1, 2, 3, 4, 5, 400].into_iter().map(wait_delay)),
        [30, 60, 120, 240, 480, 600, 600]
    );
}

#[test]
fn retry_delay_doubles_to_an_hour() {
    assert_eq!(
        secs([0, 1, 6, 7, i32::MAX].into_iter().map(retry_delay)),
        [30, 60, 1_920, 3_600, 3_600]
    );
}

#[test]
fn refusal_delay_doubles_from_a_minute_and_ends_after_eight_attempts() {
    assert_eq!(
        secs((1..8).filter_map(refusal_delay)),
        [60, 120, 240, 480, 960, 1_920, 3_600]
    );
    assert_eq!(refusal_delay(8), None);
}

#[test]
fn refuse_counts_one_revision_and_starts_again_for_the_next() {
    let now = Utc::now();
    let mut progress = Progress::default();
    for _ in 0..8 {
        progress.refuse(&lesson(1, 1), "HTTP 422", now);
    }
    assert_eq!(progress.refused.len(), 1);
    assert_eq!(progress.refused[0].attempts, 8);
    assert_eq!(progress.refused[0].retry_at, None);

    progress.refuse(&lesson(1, 2), "HTTP 422", now);
    assert_eq!(progress.refused.len(), 1);
    assert_eq!(progress.refused[0].attempts, 1);
    assert_eq!(
        progress.refused[0].retry_at,
        Some(now + Duration::minutes(1))
    );
}

#[test]
fn leave_unanswered_keeps_one_entry_and_an_answer_removes_it() {
    let now = Utc::now();
    let mut progress = Progress::default();
    progress.leave_unanswered(&lesson(1, 1), "HTTP 500", now - Duration::minutes(5));
    progress.leave_unanswered(&lesson(1, 1), &"x".repeat(900), now);
    assert_eq!(progress.unanswered.len(), 1);
    assert_eq!(progress.unanswered[0].tried_at, now);
    assert_eq!(progress.unanswered[0].error.len(), 500);
    assert!(!progress.answered);

    progress.answered(&lesson(1, 1));
    assert!(progress.unanswered.is_empty());
    assert!(progress.answered);
}
