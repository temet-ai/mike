use chrono::{Duration, Utc};

use super::super::jev;
use super::super::judge_batch;
use super::super::prompt::user_message;
use super::super::tests::{FakeJudge, answer};
use super::*;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{SpanTurn, SuppliedTopic};
use crate::store::persistence::test_support::seed_final_answers;
use crate::wire::genuine::PromptAuthor;

const TAG: &str = "Done. <mem:recall topic=\"deploy\"/>";

fn item(final_reply: &str, delivered: Option<bool>) -> PendingVerdict {
    PendingVerdict {
        supplied_at: Utc::now(),
        source_revision: String::new(),
        item_id: 1,
        item_kind: "topic".to_owned(),
        route: "tether".to_owned(),
        chance: Some(1.0),
        item_text:
            "Project memory topic relevant here: deploy — seen before: Use the script · lesson 5."
                .to_owned(),
        lesson_id: None,
        thread_id: None,
        session_id: 5,
        session_uuid: uuid::Uuid::nil(),
        turn_id: 9,
        asker: PromptAuthor::Person,
        user_prompt: Some("deploy it".to_owned()),
        final_reply: Some(final_reply.to_owned()),
        tools_used: Vec::new(),
        files_touched: Vec::new(),
        next_request_id: None,
        next_message: None,
        thread_call: None,
        receipt: None,
        topic: Some(TopicRecall {
            topic: "deploy".to_owned(),
            came: delivered == Some(true),
            followed: delivered.is_some(),
        }),
        supplied_tool_calls: Vec::new(),
        span: Vec::new(),
    }
}

fn ruled(final_reply: &str, delivered: Option<bool>) -> Option<(String, String)> {
    judgment(&item(final_reply, delivered)).map(|a| (a.verdict, a.rationale))
}

#[test]
fn topic_row_with_recall_tag_composes_used() {
    for (delivered, came) in [
        (Some(true), "its lessons were in the next turn"),
        (Some(false), "its lessons were not in the next turn"),
        (None, "there was no next turn to put its lessons in"),
    ] {
        assert_eq!(
            ruled(TAG, delivered),
            Some((
                "used".to_owned(),
                format!("The final reply asks for this topic with a recall tag, and {came}.")
            ))
        );
    }
}

#[test]
fn topic_row_without_its_own_recall_tag_is_left_to_the_judge() {
    assert_eq!(ruled("Done.", Some(false)), None);
    assert_eq!(
        ruled("<mem:recall topic=\"tests\"/>", Some(false)),
        None,
        "a tag for another topic is no use of this one"
    );
}

fn machine_turn(turn_id: i64, final_reply: &str) -> SpanTurn {
    SpanTurn {
        turn_id,
        opened_by: Some("task-notification".to_owned()),
        opening: "The build ended.".to_owned(),
        final_reply: final_reply.to_owned(),
        files: Vec::new(),
        tool_calls: Vec::new(),
    }
}

#[test]
fn topic_row_asked_for_in_a_machine_turn_composes_used() {
    for (replies, delivered, came) in [
        (["Done.", TAG], Some(true), "were in the next turn"),
        (["Done.", TAG], Some(false), "were not in the next turn"),
        (["Done.", TAG], None, "there was no next turn"),
        ([TAG, "Done."], None, "were not in the next turn"),
    ] {
        let mut row = item("The build runs.", delivered);
        row.span = vec![machine_turn(10, replies[0]), machine_turn(11, replies[1])];
        let answer = judgment(&row).map(|answer| (answer.verdict, answer.rationale));
        let (verdict, rationale) = answer.unwrap_or_default();
        assert_eq!(verdict, "used");
        assert!(rationale.contains(came), "{rationale}");
    }
}

#[test]
fn topic_row_recalled_by_a_near_name_composes_used() {
    assert!(ruled("<mem:recall topic=\"deploys\"/>", Some(true)).is_some());
}

#[test]
fn topic_row_shows_both_recall_facts_to_the_judge() {
    let row = item("Done.", Some(false));
    assert_eq!(
        jev::state(&row)["memory"]["topic_recall"],
        serde_json::json!({
            "note": POINTER,
            "recall_tag_in_final_reply": false,
            "recall_block_in_next_turn": false,
        })
    );
    assert!(
        user_message(&row)
            .contains("recall tag in the final reply: no\nrecall block in the next turn: no")
    );
    let mut lesson = row;
    lesson.topic = None;
    assert!(jev::state(&lesson)["memory"].get("topic_recall").is_none());
    assert!(!user_message(&lesson).contains("recall tag in the final reply"));
}

#[tokio::test]
async fn topic_row_with_recall_tag_is_stored_as_used_without_asking_the_judge() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let pool = f.handle.pool();
    let turns: Vec<i64> = sqlx::query_scalar(
        "UPDATE memory.operator_turns SET final_assistant_text = $1 RETURNING id",
    )
    .bind(TAG)
    .fetch_all(pool)
    .await?;
    seed_final_answers(pool, &turns).await?;
    sqlx::query("UPDATE sessions.sessions SET kind = 'interactive', kind_rule = 'entrypoint_cli'")
        .execute(pool)
        .await?;
    let topics = ["deploy", "tests"].map(|topic| SuppliedTopic {
        topic: topic.to_owned(),
        route: "tether",
        text: format!("Project memory topic relevant here: {topic}."),
    });
    f.handle
        .lessons()
        .record_supplied_topics(f.requests[0], f.session, &topics, Default::default())
        .await?;
    let judge = FakeJudge::new(vec![answer("not_applicable")]);
    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;
    assert_eq!((pass.judged, pass.failed), (2, 0), "{pass:?}");
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT i.topic, v.verdict, v.model FROM memory.supplied_items i
           JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
          WHERE i.item_kind = 'topic' ORDER BY i.topic",
    )
    .fetch_all(pool)
    .await?;
    let expected = [
        ("deploy", "used", DECIDED_BY),
        ("tests", "not_applicable", "fake-judge"),
    ]
    .map(|(t, v, m)| (t.to_owned(), v.to_owned(), m.to_owned()));
    assert_eq!(rows, expected);
    Ok(())
}
