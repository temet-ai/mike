use chrono::{DateTime, Duration, SubsecRound as _, Utc};
use sqlx::PgPool;

use super::{SOURCE, asked_again, asked_of_item, pointed};
use crate::judge_worker::ownership_test_support::seed_turns;
use crate::llm::decisions::learning::digest_of;
use crate::store::persistence::test_support::TestDb;

async fn say(pool: &PgPool, turn: i64, text: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.operator_turns SET user_prompt = $2, opened_by = 'operator' WHERE id = $1",
    )
    .bind(turn)
    .bind(text)
    .execute(pool)
    .await?;
    Ok(())
}

async fn link(pool: &PgPool, [earlier, later, message]: [i64; 3]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.reply_links
             (message_id, session_id, later_turn_id, earlier_turn_id, read_as, is_quoted, read_at)
         SELECT start_request_id, session_id, $2, $3, 'the_later_exchange', false, now()
           FROM memory.operator_turns WHERE id = $1",
    )
    .bind(message)
    .bind(later)
    .bind(earlier)
    .execute(pool)
    .await?;
    Ok(())
}

async fn answered_live(pool: &PgPool, message: i64, at: DateTime<Utc>) -> anyhow::Result<()> {
    sqlx::query(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                 (id, point, variant, subject_key, group_key, eligibility, session_id, request_id,
                  first_asked_at, known_until)
             SELECT gen_random_uuid(), 'correction_classifier', 'correction_link_v1',
                    'request:' || t.start_request_id, 'g', 'eligible', t.session_id,
                    t.start_request_id, $2, $2
               FROM memory.operator_turns t WHERE t.id = $1
             RETURNING id, subject_key
         ), tried AS (
             INSERT INTO decisions.attempts
                 (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
             SELECT gen_random_uuid(), id, 'active', 'rule', 'answered', 'rule/x', 'r', $2 FROM due
             RETURNING id, opportunity_id
         ), item AS (
             INSERT INTO decisions.items
                 (opportunity_id, question_key, axis, item_key, position, target_type)
             SELECT id, 'answers_turn', 'answers_turn', subject_key, 0, 'choice' FROM due
             RETURNING id
         )
         INSERT INTO decisions.effects
             (attempt_id, opportunity_id, item_id, consumer, action, effective, status, decided_at)
         SELECT t.id, t.opportunity_id, i.id, 'reply_links', 'none',
                to_jsonb('the_later_exchange'::text), 'no_action', $2
           FROM tried t, item i",
    )
    .bind(message)
    .bind(at)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_message_that_names_the_earlier_exchange_stands_beside_the_live_answer()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_isolated().await?;
    let persist = db.persist().await?;
    let turns = seed_turns(&persist, 3).await?;
    let [earlier, later, message] = turns[..] else {
        anyhow::bail!("three turns are seeded");
    };
    let (pool, now) = (persist.pool(), Utc::now().trunc_subsecs(3));
    say(pool, earlier, "please look at #198 in the parser").await?;
    say(pool, later, "please rename the settings page").await?;
    say(pool, message, "is #198 merged").await?;
    link(pool, [earlier, later, message]).await?;
    answered_live(pool, message, now).await?;

    let since = now - Duration::days(3);
    let found = pointed(&persist, since, now).await?;
    assert_eq!(found.examples.len(), 1);
    let example = &found.examples[0];
    assert_eq!(example.source, SOURCE);
    assert_eq!(example.target, "the_earlier_exchange");
    assert_eq!(example.incumbent.as_deref(), Some("the_later_exchange"));
    assert_eq!(example.decided_at, now);
    let again = asked_again(&persist, &example.source_key).await?;
    let again = again.ok_or_else(|| anyhow::anyhow!("the message is gone"))?;
    let kept = example.ask.clone().unwrap_or_default();
    assert_eq!(
        kept["digest"],
        digest_of(&again["state"], &again["questions"])
    );

    let items: Vec<String> =
        sqlx::query_scalar("SELECT 'item:' || id FROM decisions.items ORDER BY id")
            .fetch_all(pool)
            .await?;
    assert_eq!(items.len(), 1);
    assert_eq!(asked_of_item(&persist, &items[0]).await?, Some(again));

    say(pool, message, "is #300 merged").await?;
    assert!(pointed(&persist, since, now).await?.examples.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}
