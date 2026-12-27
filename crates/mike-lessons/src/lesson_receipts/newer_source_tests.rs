use chrono::{Duration, Utc};

use super::sweep::sweep;
use super::sweep_tests::supplied;
use crate::store::persistence::supplied_items::tests::Fixture;

#[tokio::test]
async fn sweep_reads_an_old_receipt_again_only_where_the_newer_source_can_say_more()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let names_a_command = "Before running `tide table print`, read the log.";
    let command = supplied(&f, f.requests[0], names_a_command).await?;
    let other = supplied(&f, f.requests[1], "Read the log before deploying.").await?;
    let checked = Utc::now() + Duration::hours(1);
    sqlx::query(
        "INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, unsettled, available_at, recorded_at, writer, source, source_key,
                 exposed_at, both_ways, checked_at)
         SELECT item, 1, 'opportunity_unclear', $2, $2, 'session', 'lesson_action_v2', 'turn:1', now(), false, $2
           FROM unnest($1::bigint[]) AS item",
    )
    .bind([command, other])
    .bind(checked)
    .execute(f.handle.pool())
    .await?;

    let read = sweep(&f.handle, checked + Duration::hours(1)).await?;
    assert_eq!(read.looked_at, 1);
    let sources: Vec<(i64, String)> = sqlx::query_as(
        "SELECT supplied_item_id, source FROM decisions.lesson_receipts ORDER BY supplied_item_id",
    )
    .fetch_all(f.handle.pool())
    .await?;
    let expected = [(command, "lesson_moment_v3"), (other, "lesson_action_v2")];
    assert_eq!(
        sources,
        expected.map(|(item, source)| (item, source.to_owned()))
    );
    f._db.cleanup().await
}
