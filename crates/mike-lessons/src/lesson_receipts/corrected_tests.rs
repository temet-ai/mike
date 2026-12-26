use chrono::{DateTime, Utc};

use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::test_support::{seed_blind_reply, seed_corrections};

async fn settled(f: &Fixture, request: usize, verdict: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH item AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, item_text)
             SELECT r.session_id, r.id, 'lesson', $2, 'proxy', 'given'
               FROM requests.requests r WHERE r.id = $1
             RETURNING id)
         INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, available_at, writer, source, source_key,
                 exposed_at)
         SELECT id, 1, $3, now() - interval '1 hour', 'session', 'lesson_action_v1', 'tool:1', now()
           FROM item
         RETURNING supplied_item_id",
    )
    .bind(f.requests[request])
    .bind(f.lessons[0])
    .bind(verdict)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn says(f: &Fixture, item: i64) -> anyhow::Result<(String, DateTime<Utc>)> {
    Ok(sqlx::query_as(
        "SELECT verdict, available_at FROM decisions.independent_supply_verdicts
          WHERE supplied_item_id = $1",
    )
    .bind(item)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn change(f: &Fixture, sql: &'static str, id: i64) -> anyhow::Result<()> {
    let changed = sqlx::query(sql).bind(id).execute(f.handle.pool()).await?;
    anyhow::ensure!(changed.rows_affected() == 1, "{sql}");
    Ok(())
}

#[tokio::test]
async fn a_blind_yes_about_one_supply_makes_only_that_receipt_a_correction() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let used = settled(&f, 0, "used").await?;
    let ignored = settled(&f, 0, "ignored").await?;
    let beside_it = settled(&f, 0, "used").await?;
    let never_applied = settled(&f, 0, "not_applicable").await?;
    let first = says(&f, never_applied).await?.1;
    let checks = seed_corrections(f.handle.pool(), &[used, ignored, never_applied]).await?;
    let read_again = "UPDATE decisions.lesson_receipts SET revision = revision + 1
                       WHERE supplied_item_id = $1";
    change(&f, read_again, used).await?;

    assert_eq!(says(&f, used).await?.0, "came_back");
    assert_eq!(says(&f, ignored).await?.0, "corrected_anyway");
    assert_eq!(says(&f, beside_it).await?.0, "used", "nobody was asked");
    assert_eq!(
        says(&f, never_applied).await?,
        ("not_applicable".to_owned(), first)
    );

    seed_blind_reply(f.handle.pool(), checks[0], "no").await?;
    assert_eq!(says(&f, used).await?.0, "used", "he said both");
    assert_eq!(says(&f, ignored).await?.0, "corrected_anyway");
    Ok(())
}

const ANOTHER_MESSAGE: &str = "
    UPDATE memory.turn_facts f SET next_genuine_request_id = r.id
      FROM memory.supplied_items i JOIN requests.requests r ON r.id = i.request_id
     WHERE i.id = $1 AND f.operator_turn_id = r.operator_turn_id";
const BY_A_PROGRAM: &str = "
    UPDATE memory.turn_facts f SET prompt_kind = 'launcher'
      FROM memory.supplied_items i JOIN requests.requests r ON r.id = i.request_id
     WHERE i.id = $1 AND f.operator_turn_id = r.operator_turn_id";
const LEFT_OUT: &str = "
    WITH batch AS (
        INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
        VALUES (gen_random_uuid()::text, '{}', '{}', 'test') RETURNING id)
    INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
    SELECT i.session_id, r.operator_turn_id, 'probe_prompt', batch.id
      FROM batch, memory.supplied_items i JOIN requests.requests r ON r.id = i.request_id
     WHERE i.id = $1";

#[tokio::test]
async fn a_blind_yes_stops_counting_once_it_is_about_something_else() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let changes = [
        ("another message answers the turn", ANOTHER_MESSAGE),
        ("a program wrote the prompt", BY_A_PROGRAM),
        ("the turn is left out", LEFT_OUT),
    ];
    let mut items = Vec::new();
    for request in 0..changes.len() {
        items.push(settled(&f, request, "used").await?);
    }
    seed_corrections(f.handle.pool(), &items).await?;
    for (item, (why, sql)) in items.into_iter().zip(changes) {
        let (verdict, corrected_at) = says(&f, item).await?;
        assert_eq!(verdict, "came_back", "before {why}");
        change(&f, sql, item).await?;
        let (verdict, settled_at) = says(&f, item).await?;
        assert_eq!(verdict, "used", "{why}");
        assert!(settled_at <= corrected_at);
    }
    Ok(())
}
