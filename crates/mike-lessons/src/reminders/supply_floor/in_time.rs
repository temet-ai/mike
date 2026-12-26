use std::time::Duration;

use tokio::time::Instant;
use uuid::Uuid;

use super::Candidate;
use crate::api::lesson_delivery::prompt_trace;

const KEPT_FOR_THE_ANSWER: Duration = Duration::from_millis(20);
const QUESTIONS_IN_TIME: usize = 3;

pub(super) fn answer_by() -> Option<Instant> {
    prompt_trace().and_then(|(_, deadline)| deadline.checked_sub(KEPT_FOR_THE_ANSWER))
}

pub(super) fn prompt_id() -> Option<Uuid> {
    prompt_trace().map(|(id, _)| id)
}

pub(super) async fn heard<T>(call: impl Future<Output = T>) -> Option<T> {
    match answer_by() {
        None => Some(call.await),
        Some(by) => tokio::time::timeout_at(by, call).await.ok(),
    }
}

pub(super) fn split<'a, 'b>(
    lessons: &'a [Candidate<'b>],
) -> (&'a [Candidate<'b>], &'a [Candidate<'b>]) {
    if answer_by().is_none() {
        return (lessons, &[]);
    }
    first_questions(lessons, QUESTIONS_IN_TIME)
}

fn first_questions<'a, 'b>(
    lessons: &'a [Candidate<'b>],
    most: usize,
) -> (&'a [Candidate<'b>], &'a [Candidate<'b>]) {
    let mut questions = 0;
    let fit = lessons
        .iter()
        .take_while(|lesson| {
            questions += if lesson.situational { 2 } else { 1 };
            questions <= most
        })
        .count();
    lessons.split_at(fit.max(1).min(lessons.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(id: i64, situational: bool) -> Candidate<'static> {
        Candidate {
            id,
            kind: "correction",
            text: "a rule",
            situational,
            topic_line: false,
        }
    }

    #[test]
    fn the_highest_ranked_lessons_that_fit_the_time_are_asked_about_first() {
        let sizes = |situational: &[bool]| {
            let lessons: Vec<_> = situational.iter().map(|is| lesson(1, *is)).collect();
            let (now, later) = first_questions(&lessons, QUESTIONS_IN_TIME);
            (now.len(), later.len())
        };
        assert_eq!(sizes(&[false; 5]), (3, 2));
        assert_eq!(sizes(&[true, false, false]), (2, 1));
        assert_eq!(sizes(&[false, true]), (2, 0), "two questions are left");
        assert_eq!(sizes(&[false, false, true]), (2, 1), "one is not enough");
        assert_eq!(sizes(&[true, true]), (1, 1));
        assert_eq!(sizes(&[false]), (1, 0));
        assert_eq!(sizes(&[]), (0, 0));
    }

    #[test]
    fn a_call_without_a_deadline_asks_about_every_lesson() {
        let lessons = [lesson(1, true), lesson(2, true), lesson(3, true)];
        assert_eq!(split(&lessons).0.len(), 3);
    }
}
