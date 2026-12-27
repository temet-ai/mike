use chrono::{Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{AskedRow, PastDecision, decisions};
use crate::lesson_receipts::candidates::tests::hold;
use crate::lesson_receipts::sweep::sweep;
use crate::store::persistence::supplied_items::tests::Fixture;

const ASKED: &str = "ship the tide table to the harbour office today";

fn decision(task: &str, later: &[(i64, &str)]) -> PastDecision {
    PastDecision {
        task: task.to_owned(),
        later: later
            .iter()
            .map(|(request, prompt)| (*request, (*prompt).to_owned()))
            .collect(),
    }
}

#[test]
fn request_of_the_one_later_turn_with_the_same_words_is_found() {
    let among_others = decision(ASKED, &[(1, "yes"), (2, ASKED), (3, "and the map")]);
    assert_eq!(among_others.request(), Some(2));

    let spaced = decision("yes,\n  go   ahead", &[(4, "yes,\n\ngo ahead ")]);
    assert_eq!(spaced.request(), Some(4));

    let within = format!("<ide_opened_file>quay.txt</ide_opened_file>\n{ASKED}\n");
    assert_eq!(decision(ASKED, &[(5, &within)]).request(), Some(5));
}

#[test]
fn request_is_unknown_when_the_words_are_missing_repeated_or_only_a_part() {
    for (task, later) in [
        ("", vec![(1, "")]),
        (ASKED, vec![]),
        (ASKED, vec![(1, "ship the tide table")]),
        (ASKED, vec![(1, ASKED), (2, ASKED)]),
        ("yes", vec![(1, "yes, and then\nyes\nto the rest")]),
        (
            ASKED,
            vec![(
                1,
                "please ship the tide table to the harbour office today, all of it",
            )],
        ),
    ] {
        assert_eq!(decision(task, &later).request(), None, "{task}: {later:?}");
    }
}

#[test]
fn request_of_a_long_prompt_is_found_by_the_part_of_it_that_was_asked_about() {
    let prompt = format!("open the lock {} close the lock", "and wait ".repeat(600));
    let two_ends = crate::reminders::supply_floor::state::both_ends(&prompt);
    let last_words = crate::llm::decisions::text::tail_chars(&prompt, 1_500);
    for asked in [two_ends.as_str(), last_words] {
        assert!(asked.len() < prompt.len());
        assert_eq!(decision(asked, &[(7, &prompt)]).request(), Some(7));
        let went_on = format!("{prompt} and leave");
        assert_eq!(decision(asked, &[(8, &went_on)]).request(), None);
    }
}

#[test]
fn decisions_keep_one_that_no_turn_followed() {
    let row = |decision: u128, turn: Option<(i64, &str)>| AskedRow {
        opportunity_id: Uuid::from_u128(decision),
        task: ASKED.to_owned(),
        request_id: turn.map(|(request, _)| request),
        prompt: turn.map(|(_, prompt)| prompt.to_owned()),
    };
    let found = decisions(vec![
        row(1, Some((1, "yes"))),
        row(1, Some((2, ASKED))),
        row(2, None),
    ]);
    let requests: Vec<Option<i64>> = found.values().map(PastDecision::request).collect();
    assert_eq!(requests, [Some(2), None]);
}

const MOMENT: &str = "Before deploying, read the log.";

fn filled_in() -> Value {
    json!({"past": true, "linked": false, "revision": "", "numbers": false})
}

async fn asked_with(f: &Fixture, request: i64, prompt: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = $2 WHERE start_request_id = $1")
        .bind(request)
        .bind(prompt)
        .execute(f.handle.pool())
        .await?;
    Ok(())
}

async fn receipts(f: &Fixture) -> anyhow::Result<Vec<(i64, Option<bool>, String)>> {
    Ok(sqlx::query_as(
        "SELECT item_id, applicable, source FROM decisions.lesson_candidate_receipts ORDER BY item_id",
    )
    .fetch_all(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn sweep_reads_what_an_old_decision_kept_back_through_the_words_it_was_asked_about()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let (first, second) = (f.requests[0], f.requests[1]);
    asked_with(&f, first, "ship the tide table").await?;
    asked_with(&f, second, "and now the map").await?;
    let (held, _) = hold(&f.handle, first, (MOMENT, filled_in())).await?;
    let (_, reworded) = hold(&f.handle, first, (MOMENT, filled_in())).await?;
    let (_, given) = hold(&f.handle, first, (MOMENT, filled_in())).await?;
    hold(&f.handle, second, (MOMENT, filled_in())).await?;
    sqlx::query("UPDATE memory.lessons SET text = 'Read the log.' WHERE id = $1")
        .bind(reworded)
        .execute(f.handle.pool())
        .await?;
    sqlx::query(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text)
         SELECT session_id, id, 'lesson', $2, 'tether', $3 FROM requests.requests WHERE id = $1",
    )
    .bind(first)
    .bind(given)
    .bind(MOMENT)
    .execute(f.handle.pool())
    .await?;

    let now = Utc::now() + Duration::hours(2);
    let read = sweep(&f.handle, now).await?;
    assert_eq!((read.past_linked, read.kept_back), (3, 1));
    let expected = vec![(held, Some(false), "lesson_moment_v3".to_owned())];
    assert_eq!(receipts(&f).await?, expected);
    let looked_for: (i64, i64) =
        sqlx::query_as("SELECT count(*), count(request_id) FROM decisions.past_lesson_requests")
            .fetch_one(f.handle.pool())
            .await?;
    assert_eq!(
        looked_for,
        (4, 3),
        "the words of the fourth were in no turn"
    );

    let again = sweep(&f.handle, now + Duration::hours(1)).await?;
    assert_eq!((again.past_linked, again.kept_back), (0, 0), "read once");
    f._db.cleanup().await
}
