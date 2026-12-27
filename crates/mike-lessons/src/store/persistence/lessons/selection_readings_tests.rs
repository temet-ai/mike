use serde_json::json;

use crate::lesson_receipts::candidates::tests::{hold, read_as};
use crate::lesson_use::examples::examples;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

async fn read_by_a_session(
    f: &SituationFixture,
    item: i64,
    (question, target): (&str, bool),
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.learning_examples
                (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
                 target, writer, source, source_version, source_key, revision)
         SELECT o.point, o.variant, i.axis, i.item_key, o.group_key, o.session_id, o.first_asked_at,
                o.first_asked_at, '{\"words\": 1}', $3, 'session',
                'session_observation_v1', 1, 'item:' || i.id, 1
           FROM decisions.items asked
           JOIN decisions.opportunities o ON o.id = asked.opportunity_id
           JOIN decisions.items i
             ON i.opportunity_id = o.id AND i.question_key = $2 || split_part(asked.question_key, '_', 2)
          WHERE asked.id = $1",
    )
    .bind(item)
    .bind(question)
    .bind(target.to_string())
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn receipt_left_open(f: &SituationFixture, item: i64) -> anyhow::Result<()> {
    read_as(&f.handle, item, (false, false)).await?;
    sqlx::query(
        "UPDATE decisions.lesson_candidate_receipts
            SET applicable = NULL, unsettled = 'no_checkable_action' WHERE item_id = $1",
    )
    .bind(item)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn what_a_session_read_trains_only_while_it_stands_and_no_receipt_has_an_answer()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    sqlx::query(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t WHERE t.start_request_id = r.id",
    )
    .execute(f.handle.pool())
    .await?;
    let text = "Before deploying, read the log.";
    let (item, _) = hold(&f.handle, f.requests[4], (text, json!({}))).await?;
    receipt_left_open(&f, item).await?;
    let unread = lessons().selection_evidence_mark().await?;

    read_by_a_session(&f, item, ("lesson_", true)).await?;
    let half_read = lessons().selection_evidence_mark().await?;
    assert_ne!(half_read, unread);
    let newest = lessons().newest_lesson_receipt_at().await?;
    let now = f.database_now().await?;
    assert_eq!(examples(&f.rebuilt().await?, now).len(), 0, "its situation");

    read_by_a_session(&f, item, ("situation_", false)).await?;
    let read = lessons().selection_evidence_mark().await?;
    assert_ne!(read, half_read);
    let found = examples(&f.rebuilt().await?, now);
    let cases: Vec<_> = found
        .iter()
        .map(|row| (row.item_id, row.said.applied, row.only_trains))
        .collect();
    assert_eq!(cases, [(-item, Some(false), true)]);
    assert_eq!(
        lessons().newest_lesson_receipt_at().await?,
        newest,
        "a reading moves no window"
    );

    sqlx::query(
        "UPDATE decisions.lesson_candidate_receipts
            SET applicable = true, unsettled = NULL WHERE item_id = $1",
    )
    .bind(item)
    .execute(f.handle.pool())
    .await?;
    assert_ne!(lessons().selection_evidence_mark().await?, read);
    assert_eq!(
        examples(&f.rebuilt().await?, now).len(),
        0,
        "a receipt says it"
    );
    f.db.cleanup().await
}
