use std::time::Duration;

use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use super::{AskedQuestion, NewPairAnswer, PairAnswer};
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_session_turns,
};

const DUE: Duration = Duration::from_secs(900);
const HOLD: Duration = Duration::from_secs(300);
const WEEKS: i64 = 12;

async fn two_turns(pool: &PgPool) -> anyhow::Result<(i64, i64)> {
    let project = seed_project(pool, "/srv/repeats-kept").await?;
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(session)
    .bind(project)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &session.to_string(), project, 2).await?;
    Ok(
        sqlx::query_as("SELECT min(id), max(id) FROM memory.operator_turns")
            .fetch_one(pool)
            .await?,
    )
}

#[tokio::test]
async fn pair_answer_counts_until_a_text_or_the_question_changes() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let (first, second) = two_turns(persist.pool()).await?;
    let question = |set, wording: &str| AskedQuestion {
        set,
        wording: json!(wording),
    };
    let asked = question("v1", "the same request?");
    let texts = ["push it".to_owned(), "send it off".to_owned()];
    let answer = |text, same| NewPairAnswer {
        a: (second, text),
        b: (first, "push it"),
        same,
    };
    let gone = NewPairAnswer {
        a: (first, "push it"),
        b: (i64::MAX, "a message that was deleted"),
        same: Some(0.4),
    };

    let eval = persist.eval();
    eval.keep_repeat_pair_answers(&asked, None, &[answer("send it off", Some(0.9)), gone])
        .await?;
    let reworded = question("v1", "one and the same request?");
    let after_rewording = eval.repeat_pair_answers(&reworded, &texts).await?;
    let newer = question("v2", "the same request?");
    eval.keep_repeat_pair_answers(&newer, None, &[answer("send it off", None)])
        .await?;
    let kept = eval.repeat_pair_answers(&asked, &texts).await?;
    let by_the_newer = eval.repeat_pair_answers(&newer, &texts).await?;
    eval.keep_repeat_pair_answers(&asked, None, &[answer("send it off now", Some(0.2))])
        .await?;
    let after_the_text_changed = eval.repeat_pair_answers(&asked, &texts).await?;
    let copies: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM eval.repeat_pair_answers
          WHERE num_nonnulls(text_a, text_b) > 0 OR num_nonnulls(digest_a, digest_b) < 2",
    )
    .fetch_one(persist.pool())
    .await?;
    sqlx::query(
        "UPDATE eval.repeat_pair_answers
            SET text_a = 'push it', text_b = 'send it off', digest_a = NULL, digest_b = NULL
          WHERE question_set = 'v2'",
    )
    .execute(persist.pool())
    .await?;
    let kept_as_text = eval.repeat_pair_answers(&newer, &texts).await?;
    db.cleanup().await?;

    let expected = |same| PairAnswer {
        text_a: "push it".to_owned(),
        text_b: "send it off".to_owned(),
        same,
    };
    assert_eq!(kept, [expected(Some(0.9))]);
    assert_eq!(by_the_newer, [expected(None)]);
    assert_eq!(kept_as_text, [expected(None)]);
    assert_eq!(copies, 0);
    assert_eq!(after_rewording, []);
    assert_eq!(after_the_text_changed, []);
    Ok(())
}

#[tokio::test]
async fn renewal_is_claimed_by_one_and_a_late_one_stores_nothing() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let eval = persist.eval();

    let first = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    let while_held = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    sqlx::query("UPDATE eval.repeat_results SET claimed_until = now() - interval '1 second'")
        .execute(persist.pool())
        .await?;
    let after_it_ran_out = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    let late = eval
        .store_repeat_result(WEEKS, 1, &json!({"from": "late"}))
        .await?;
    let in_time = eval
        .store_repeat_result(WEEKS, 2, &json!({"from": "in time"}))
        .await?;
    let kept = eval.repeat_result(WEEKS).await?;
    let while_fresh = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    sqlx::query("UPDATE eval.repeat_results SET computed_at = now() - interval '15 minutes'")
        .execute(persist.pool())
        .await?;
    let once_due = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    let aged = eval.repeat_result(WEEKS).await?;
    db.cleanup().await?;

    assert_eq!(
        (first, while_held, after_it_ran_out),
        (Some(1), None, Some(2))
    );
    assert_eq!((late, in_time), (false, true));
    assert_eq!(
        kept.map(|kept| kept.result),
        Some(json!({"from": "in time"}))
    );
    assert_eq!((while_fresh, once_due), (None, Some(3)));
    assert!(aged.is_some_and(|kept| kept.age >= DUE));
    Ok(())
}

#[tokio::test]
async fn a_result_is_not_served_once_a_turn_was_left_out_after_it_was_read() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let eval = persist.eval();
    let (first, _) = two_turns(persist.pool()).await?;
    let page = json!({"from": "the page"});

    let claim = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('left out', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT t.session_id, t.id, 'scratch_project', batch.id
           FROM memory.operator_turns t CROSS JOIN batch WHERE t.id = $1",
    )
    .bind(first)
    .execute(persist.pool())
    .await?;
    eval.store_repeat_result(WEEKS, claim.unwrap_or_default(), &page)
        .await?;
    let read_before_it = eval.repeat_result(WEEKS).await?;
    let again = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    eval.store_repeat_result(WEEKS, again.unwrap_or_default(), &page)
        .await?;
    let read_after_it = eval.repeat_result(WEEKS).await?;
    let nothing_due = eval.claim_repeat_renewal(WEEKS, DUE, HOLD).await?;
    db.cleanup().await?;

    assert_eq!((claim, again, nothing_due), (Some(1), Some(2), None));
    assert_eq!(read_before_it, None);
    assert_eq!(read_after_it.map(|kept| kept.result), Some(page));
    Ok(())
}
