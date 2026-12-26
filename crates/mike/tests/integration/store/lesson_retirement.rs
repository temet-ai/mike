use mike::store::persistence::PersistHandle;
use mike::store::persistence::lessons_repo::LessonsPersist as _;
use mike::store::persistence::test_support;

use super::lesson_relations::lesson;
use super::supplied_sessions::{retired, supply_in_sessions};
use crate::test_db::TestDb;

pub(super) async fn saving_session(handle: &PersistHandle, project: i64) -> anyhow::Result<i64> {
    let (pool, session) = (handle.pool(), uuid::Uuid::new_v4().to_string());
    let request =
        test_support::seed_captured_request(pool, &session, project, "primary", b"{}").await?;
    Ok(
        sqlx::query_scalar("SELECT session_id FROM requests.requests WHERE id = $1")
            .bind(request)
            .fetch_one(pool)
            .await?,
    )
}

#[tokio::test]
async fn a_lesson_that_was_held_and_sent_anyway_is_not_retired_for_being_ignored()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let pool = handle.pool();
    let path = format!("lesson-let-through-{}", uuid::Uuid::new_v4());
    let project = test_support::seed_project(pool, &path).await?;
    let chosen = lesson(&handle, project, "Bilby fixtures go into their own folder.").await?;
    let tried = lesson(&handle, project, "Potoroo logs are read from the end.").await?;
    let guessed = lesson(&handle, project, "Numbat paths start at the checkout.").await?;
    let ours = lesson(&handle, project, "Numbat traces are kept for one week.").await?;
    for lesson in [chosen, tried, guessed, ours] {
        supply_in_sessions(pool, project, lesson, &["ignored"; 12]).await?;
    }
    sqlx::query(
        "WITH taken_back AS (
             UPDATE decisions.lesson_receipts g
                SET revision = g.revision + 1, verdict = NULL, unsettled = 'conflict',
                    applicable = NULL, followed = NULL
               FROM memory.supplied_items i
              WHERE i.id = g.supplied_item_id AND i.lesson_id IN ($1, $2)
             RETURNING g.supplied_item_id, i.lesson_id)
         INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text, hand_verdict,
                 hand_checked_by, hand_checked_at)
         SELECT supplied_item_id, 'ignored', '',
                CASE WHEN lesson_id = $2 THEN 'local/qwen3-4b-decisions-2' ELSE 'claude/sonnet' END,
                '', CASE WHEN lesson_id = $1 THEN 'ignored' END,
                CASE WHEN lesson_id = $1 THEN 'operator' END,
                CASE WHEN lesson_id = $1 THEN now() END
           FROM taken_back",
    )
    .bind(guessed)
    .bind(ours)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE memory.supplied_items
            SET chance = 0.05, given_at = CASE id % 2 WHEN 0 THEN 'step' ELSE 'prompt' END
          WHERE lesson_id = $1",
    )
    .bind(tried)
    .execute(pool)
    .await?;

    let lessons = handle.lessons();
    lessons
        .retire_lessons_by_outcome(&mut *lessons.pool().acquire().await?, 10, 0.15)
        .await?;

    assert_eq!(retired(pool, chosen).await?.0.as_deref(), Some("outcome"));
    assert_eq!(retired(pool, tried).await?.0, None);
    assert_eq!(retired(pool, ours).await?.0, None);
    assert_eq!(
        retired(pool, guessed).await?.0,
        None,
        "a model's verdicts and unproven checks by hand retire nothing"
    );
    pool.close().await;
    db.cleanup().await
}

async fn reworded_unclear_or_excluded(
    pool: &sqlx::PgPool,
    lessons: [i64; 4],
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.supplied_items
            SET item_text = CASE lesson_id WHEN $1 THEN 'Words it no longer has.'
                                           WHEN $2 THEN ' Potoroo  paths\nare absolute. '
                                           ELSE item_text END,
                chance = CASE WHEN lesson_id = $3 THEN NULL ELSE chance END,
                decision_known = CASE WHEN lesson_id = $3 THEN false END
          WHERE lesson_id IN ($1, $2, $3)",
    )
    .bind(lessons[0])
    .bind(lessons[1])
    .bind(lessons[2])
    .execute(pool)
    .await?;
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('retirement', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT DISTINCT i.session_id, 'probe_prompt', batch.id
           FROM batch, memory.supplied_items i WHERE i.lesson_id = $1",
    )
    .bind(lessons[3])
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_followed_and_corrected_lesson_is_retired_unless_it_helped_more_or_nobody_can_tell()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let pool = handle.pool();
    let path = format!("lesson-corrected-{}", uuid::Uuid::new_v4());
    let project = test_support::seed_project(pool, &path).await?;
    let ignored = ["ignored"; 12];
    let said_again = [
        ["ignored"; 5].as_slice(),
        ["corrected_anyway"; 7].as_slice(),
    ]
    .concat();
    let confirmed = lesson(&handle, project, "Clear the wombat cache first.").await?;
    let helps_more = lesson(&handle, project, "Tag the bilby build.").await?;
    let missed = lesson(&handle, project, "Write plain quokka words.").await?;
    let old_words = lesson(&handle, project, "Name the numbat port.").await?;
    let reflowed = lesson(&handle, project, "Potoroo paths are absolute.").await?;
    let unclear = lesson(&handle, project, "Sort the dingo rows.").await?;
    let excluded = lesson(&handle, project, "Close the emu valve.").await?;
    for (lesson, verdicts) in [
        (confirmed, ["came_back"].as_slice()),
        (helps_more, ["used", "used", "came_back"].as_slice()),
        (missed, said_again.as_slice()),
        (old_words, ["came_back"].as_slice()),
        (reflowed, ["came_back"].as_slice()),
        (unclear, ignored.as_slice()),
        (excluded, ignored.as_slice()),
    ] {
        supply_in_sessions(pool, project, lesson, verdicts).await?;
    }
    reworded_unclear_or_excluded(pool, [old_words, reflowed, unclear, excluded]).await?;

    let lessons = handle.lessons();
    let count = lessons
        .retire_lessons_by_outcome(&mut *lessons.pool().acquire().await?, 10, 0.15)
        .await?;

    assert_eq!(count, 2);
    for lesson in [confirmed, reflowed] {
        let (kind, reason, _) = retired(pool, lesson).await?;
        assert_eq!(kind.as_deref(), Some("outcome"));
        let reason = reason.unwrap_or_default();
        assert!(
            reason.starts_with(
                "In 1 of the 1 judged sessions given its present text, the session followed it"
            ),
            "{reason}"
        );
    }
    for (lesson, why) in [
        (helps_more, "it helped more often than it was corrected"),
        (missed, "it was right, and mostly not followed"),
        (old_words, "the correction was about another text"),
        (unclear, "a draw may have sent it"),
        (excluded, "its sessions are kept out of evaluation"),
    ] {
        assert_eq!(retired(pool, lesson).await?.0, None, "{why}");
    }
    pool.close().await;
    db.cleanup().await
}
