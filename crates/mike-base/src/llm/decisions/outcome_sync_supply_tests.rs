use serde_json::json;

use super::outcome_sync_support_tests::{Env, NewRecord, pair};

enum Item {
    Lesson(i64),
    Card { thread: i64, hash: &'static str },
}

async fn supplied(
    env: &Env,
    request_id: i64,
    item: Item,
    minutes_from_now: i64,
) -> anyhow::Result<i64> {
    let (kind, lesson, thread, hash) = match item {
        Item::Lesson(id) => ("lesson", Some(id), None, None),
        Item::Card { thread, hash } => ("card", None, Some(thread), Some(hash)),
    };
    Ok(sqlx::query_scalar!(
        "INSERT INTO memory.supplied_items
             (session_id, request_id, item_kind, lesson_id, thread_id, card_hash, route,
              item_text, supplied_at)
         VALUES ($1, $2, $3, $4, $5, $6, 'proxy', 'text', now() + make_interval(mins => $7))
         RETURNING id",
        env.session_id,
        request_id,
        kind,
        lesson,
        thread,
        hash,
        i32::try_from(minutes_from_now)?,
    )
    .fetch_one(env.handle.pool())
    .await?)
}

async fn verdict(env: &Env, item_id: i64, verdict: &str, hand: Option<&str>) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO memory.supplied_item_verdicts
             (supplied_item_id, verdict, rationale, model, input_text,
              hand_verdict, hand_checked_by, hand_checked_at)
         VALUES ($1, $2, 'r', 'm', 'i', $3::text, 'operator',
                 CASE WHEN $3::text IS NULL THEN NULL ELSE now() END)",
        item_id,
        verdict,
        hand,
    )
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

async fn thread(env: &Env, slug: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO work.threads (project_id, slug, title, status)
         VALUES ($1, $2, $2, 'active') RETURNING id",
        env.project,
        slug
    )
    .fetch_one(env.handle.pool())
    .await?)
}

#[tokio::test]
async fn lesson_supply_gets_no_label_for_the_whole_call_from_a_verdict_in_the_same_session()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(1).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    let lesson = env.lesson().await?;
    let mut records = Vec::new();
    for (applied, list) in [("sent", "keep"), ("held", "hold")] {
        let mut record = NewRecord::new("lesson_supply", applied)
            .verdict(json!({ "score": 0.9, list: [lesson] }));
        record.session_id = Some(env.session_id);
        records.push(env.record(record).await?);
    }
    let item = supplied(&env, turns[0].start_request_id, Item::Lesson(lesson), 0).await?;
    verdict(&env, item, "used", None).await?;
    assert_eq!(env.sync().await?, 0);
    for record in records {
        assert!(env.labels(record).await?.is_empty());
    }
    env.finish().await
}

async fn picks(env: &Env, thread_id: i64, hash: &str) -> anyhow::Result<i64> {
    let mut record = NewRecord::new("thread_pick", "chosen");
    record.session_id = Some(env.session_id);
    let record_id = env.record(record).await?;
    sqlx::query(
        "INSERT INTO memory.keeper_supplies
             (session_uuid, thread_id, carrier, arm, resolution, signals, block_hash)
         VALUES ($1, $2, 'proxy', 'keeper', 'one', $3, $4)",
    )
    .bind(env.session_uuid)
    .bind(thread_id)
    .bind(json!([{"slug": "x", "decision_record_id": record_id}]))
    .bind(hash)
    .execute(env.handle.pool())
    .await?;
    Ok(record_id)
}

async fn card_arrives(env: &Env, thread: i64, hash: &'static str) -> anyhow::Result<i64> {
    let turns = env.turns().await?;
    let card = Item::Card { thread, hash };
    supplied(env, turns[0].start_request_id, card, 0).await
}

async fn judged_by(env: &Env, item: i64, verdict: &str, model: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
             (supplied_item_id, verdict, rationale, model, input_text)
         VALUES ($1, $2, 'r', $3, 'i')
         ON CONFLICT (supplied_item_id) DO UPDATE
            SET verdict = EXCLUDED.verdict, model = EXCLUDED.model",
    )
    .bind(item)
    .bind(verdict)
    .bind(model)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn thread_pick_is_scored_once_by_the_final_verdict_on_a_card_only_it_can_have_sent()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(1).await? else {
        return Ok(());
    };
    let (good, bad) = (thread(&env, "good").await?, thread(&env, "bad").await?);
    let right = picks(&env, good, "aaa").await?;
    let used = card_arrives(&env, good, "aaa").await?;
    let again = picks(&env, good, "aaa").await?;
    let used_again = card_arrives(&env, good, "aaa").await?;
    let wrong = picks(&env, bad, "bbb").await?;
    let ignored = card_arrives(&env, bad, "bbb").await?;
    let one = picks(&env, bad, "ccc").await?;
    let other = picks(&env, bad, "ccc").await?;
    let whose = card_arrives(&env, bad, "ccc").await?;
    for item in [used, used_again, whose] {
        judged_by(&env, item, "used", "claude/sonnet").await?;
    }
    judged_by(&env, ignored, "used", "local/small-1").await?;
    let label = |said| vec![pair(said, "sent_card_verdict")];

    assert_eq!(env.sync().await?, 1);
    assert_eq!(env.labels(right).await?, label("right"));
    assert_eq!(env.labels(wrong).await?, Vec::new(), "not final yet");
    for unproven in [again, one, other] {
        assert_eq!(env.labels(unproven).await?, Vec::new());
    }

    judged_by(&env, ignored, "ignored", "claude/sonnet").await?;
    assert_eq!(env.sync().await?, 1);
    assert_eq!(env.labels(wrong).await?, label("wrong"));
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

#[tokio::test]
async fn supply_verdict_is_scored_against_the_operators_hand_verdict() -> anyhow::Result<()> {
    let Some(env) = Env::boot(1).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    let lesson = env.lesson().await?;
    let mut ids = Vec::new();
    for hand in [Some("used"), Some("ignored"), None] {
        let item = supplied(&env, turns[0].start_request_id, Item::Lesson(lesson), 0).await?;
        verdict(&env, item, "used", hand).await?;
        let record = NewRecord::new("supply_verdict", "labelled")
            .verdict(json!({"score": 0.8, "item_id": item, "verdict": "used"}));
        ids.push(env.record(record).await?);
    }
    assert_eq!(env.sync().await?, 2);
    assert_eq!(
        env.labels(ids[0]).await?,
        vec![pair("right", "hand_verdict")]
    );
    assert_eq!(
        env.labels(ids[1]).await?,
        vec![pair("wrong", "hand_verdict")]
    );
    assert!(env.labels(ids[2]).await?.is_empty());
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

#[tokio::test]
async fn lesson_placement_is_scored_by_the_operators_placement_review() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let (accepted, declined, pending) = (
        env.lesson().await?,
        env.lesson().await?,
        env.lesson().await?,
    );
    let mut ids = Vec::new();
    for lesson in [accepted, declined, pending] {
        let record = NewRecord::new("lesson_relate", "chosen")
            .verdict(json!({"score": 0.8, "lesson_ids": [lesson]}));
        ids.push(env.record(record).await?);
    }
    for (lesson, decision) in [(accepted, "accepted"), (declined, "declined")] {
        sqlx::query!(
            "INSERT INTO memory.lesson_placement_reviews (lesson_id, decision, decided_at)
             VALUES ($1, $2, now() + interval '1 minute')",
            lesson,
            decision
        )
        .execute(env.handle.pool())
        .await?;
    }
    assert_eq!(env.sync().await?, 2);
    assert_eq!(
        env.labels(ids[0]).await?,
        vec![pair("right", "placement_review")]
    );
    assert_eq!(
        env.labels(ids[1]).await?,
        vec![pair("wrong", "placement_review")]
    );
    assert!(env.labels(ids[2]).await?.is_empty());
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

async fn archive(env: &Env, lesson: i64, reason: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.lessons
            SET archived_at = now(),
                stage_id = (SELECT id FROM memory.lesson_stages WHERE code = 'archived'),
                archived_reason_id = (SELECT id FROM memory.lesson_archived_reasons
                                       WHERE code = $2)
          WHERE id = $1",
    )
    .bind(lesson)
    .bind(reason)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn lesson_decisions_are_wrong_when_the_operator_rejected_the_lesson_and_right_once_it_survived()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let (rejected, kept, fresh, retired) = (
        env.lesson().await?,
        env.lesson().await?,
        env.lesson().await?,
        env.lesson().await?,
    );
    archive(&env, rejected, "rejected_by_operator").await?;
    archive(&env, retired, "not_a_lesson").await?;
    let mut ids = Vec::new();
    for (point, lesson, age) in [
        ("lesson_shape", rejected, 1),
        ("topic_assign", kept, 8),
        ("topic_assign", fresh, 1),
        ("lesson_shape", retired, 1),
    ] {
        let mut record =
            NewRecord::new(point, "chosen").verdict(json!({"score": 0.8, "lesson_ids": [lesson]}));
        record.age_days = age;
        ids.push(env.record(record).await?);
    }
    assert_eq!(env.sync().await?, 3);
    let source = "lesson_operator_verdict";
    assert_eq!(env.labels(ids[0]).await?, vec![pair("wrong", source)]);
    assert_eq!(env.labels(ids[1]).await?, vec![pair("right", source)]);
    assert!(env.labels(ids[2]).await?.is_empty());
    assert_eq!(env.writer(ids[0]).await?, "unknown");
    assert_eq!(env.writer(ids[1]).await?, "silence");
    assert_eq!(env.labels(ids[3]).await?, vec![pair("wrong", source)]);
    assert_eq!(env.writer(ids[3]).await?, "mixed");
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}
