use std::collections::BTreeSet;

use futures::{StreamExt as _, TryStreamExt as _};
use uuid::Uuid;

use super::blind::{Drawn, answers_were_shown, draw, open, state, store_all_ready};
use super::blind_fixture::{session, without_triggers};
use crate::api::decisions_blind_checks::drawn as drawn_over_http;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::store::persistence::{PersistError, PersistHandle};

const POINT: &str = "weasel_after";
const PERSON: Option<&str> = Some("person");

async fn decisions_of_other_sessions(persist: &PersistHandle) -> anyhow::Result<(Uuid, Uuid)> {
    let mut tx = persist.pool().begin().await?;
    let (own, reviewer) = session(persist, &mut tx, PERSON).await?;
    let (left_out, _) = session(persist, &mut tx, PERSON).await?;
    let (_, job) = session(persist, &mut tx, Some("mike_job")).await?;
    without_triggers(&mut tx).await?;
    sqlx::query(include_str!("blind_decisions.sql"))
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH excluded AS (
             INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
             VALUES ($2, 'probe_prompt', 1)
         ), neighbour AS (
             INSERT INTO memory.operator_turns
                 (id, session_id, project_id, start_request_id, end_request_id)
             OVERRIDING SYSTEM VALUE VALUES (3000, $2, 1, 3000, 3000)
         ), holds_its_words AS (
             UPDATE decisions.snapshots n SET sources = '[{\"kind\": \"turn\", \"id\": \"3000\"}]'
               FROM decisions.items i
              WHERE i.id = 44 AND n.opportunity_id = i.opportunity_id)
         UPDATE decisions.opportunities o SET session_id = CASE i.id WHEN 46 THEN $1::bigint ELSE $2::bigint END
           FROM decisions.items i
          WHERE o.id = i.opportunity_id AND i.id IN (46, 47)",
    )
    .bind(own)
    .bind(left_out)
    .execute(&mut *tx)
    .await?;
    sqlx::query(include_str!("blind_disclosures.sql"))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    answers_were_shown(persist, &[48]).await?;
    Ok((reviewer, job))
}

#[tokio::test]
async fn draw_keeps_a_fair_sample_apart_from_the_hard_cases() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let (reviewer, job) = decisions_of_other_sessions(&persist).await?;
    let refused = drawn_over_http(&persist, POINT, job).await;
    let refused = refused.err().map(|(status, _)| status.as_u16());
    assert_eq!(refused, Some(409));
    let first = drawn_over_http(&persist, POINT, reviewer).await;
    let first = first.map_err(|(status, why)| anyhow::anyhow!("{status}: {}", why.0))?;
    let given: BTreeSet<&String> = first
        .as_object()
        .into_iter()
        .flatten()
        .map(|f| f.0)
        .collect();
    assert_eq!(
        given.into_iter().collect::<Vec<_>>(),
        ["key", "number", "path", "point"]
    );
    let drawn = all_draws(&persist, POINT, reviewer).await?;
    let wrong: i64 = sqlx::query_scalar(
        "SELECT count(*)
           FROM decisions.blind_checks b
           JOIN decisions.items i ON i.id = b.item_id
          WHERE b.is_uniform <> (hashtextextended(
                    'weasel_after/' || i.axis || '/' || i.item_key, 718) & 1 = 0)
             OR (NOT b.is_uniform AND b.stratum <> 'uncertain')
             OR b.item_id > 50",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(wrong, 0);
    let left: Vec<i64> = sqlx::query_scalar(
        "SELECT i.id
           FROM decisions.items i
          WHERE i.id <= 50
            AND NOT EXISTS (SELECT 1 FROM decisions.blind_checks b WHERE b.item_id = i.id)",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(1 + drawn.len() + left.len(), 50);
    assert!(
        left.iter().all(|id| id % 5 != 0),
        "a hard case was left out"
    );
    assert!(
        [44, 46, 47, 48].iter().all(|id| left.contains(id)),
        "its own, a left-out or a seen decision was drawn"
    );
    assert!(left.contains(&39), "another call had shown the same answer");
    assert!(
        [40, 41, 42].iter().all(|id| !left.contains(id)),
        "the answer was to a different question, at a different point, or shown later"
    );
    let shown: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM decisions.items
          WHERE id BETWEEN 39 AND 42 AND decisions.answer_was_shown(id, now())",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(shown, [39]);
    persist.pool().close().await;
    db.cleanup().await
}

async fn all_draws(
    persist: &PersistHandle,
    point: &'static str,
    reviewer: Uuid,
) -> Result<Vec<Drawn>, PersistError> {
    futures::stream::try_unfold((), |()| async {
        let next = draw(persist, point, reviewer).await?;
        Ok::<_, PersistError>(next.map(|check| (check, ())))
    })
    .take(60)
    .try_collect()
    .await
}

type Kept = (i64, String, bool);

async fn every_supply_drawn(persist: &PersistHandle) -> anyhow::Result<Vec<Kept>> {
    let mut tx = persist.pool().begin().await?;
    let (_, reviewer) = session(persist, &mut tx, PERSON).await?;
    without_triggers(&mut tx).await?;
    sqlx::query(include_str!("blind_supplies.sql"))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    all_draws(persist, "supply_verdict", reviewer).await?;
    Ok(sqlx::query_as(
        "SELECT item_id, stratum, is_uniform FROM decisions.blind_checks ORDER BY item_id",
    )
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn a_supply_that_a_receipt_settled_is_drawn_and_never_as_a_fair_sample() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let kept = every_supply_drawn(&persist).await?;
    let (settled, asked): (Vec<Kept>, Vec<Kept>) = kept
        .into_iter()
        .partition(|(_, stratum, _)| stratum == "settled");
    let items: Vec<i64> = settled.iter().map(|(item, ..)| *item).collect();
    assert_eq!(items, [21, 22, 23, 24, 25, 26]);
    assert!(settled.iter().all(|(.., is_uniform)| !is_uniform));
    assert!(asked.iter().all(|(item, ..)| *item <= 20));
    assert!(asked.iter().any(|(.., is_uniform)| *is_uniform));
    persist.pool().close().await;
    db.cleanup().await
}

async fn with_the_replies(persist: &PersistHandle) -> anyhow::Result<()> {
    let mut tx = persist.pool().begin().await?;
    let (person, _) = session(persist, &mut tx, PERSON).await?;
    let (job, _) = session(persist, &mut tx, Some("mike_job")).await?;
    let (unknown, _) = session(persist, &mut tx, None).await?;
    let (elsewhere, _) = session(persist, &mut tx, PERSON).await?;
    let (left_out, _) = session(persist, &mut tx, PERSON).await?;
    without_triggers(&mut tx).await?;
    sqlx::query(include_str!("blind_decisions.sql"))
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!("blind_replies.sql"))
        .bind(person)
        .bind(job)
        .bind(unknown)
        .bind(elsewhere)
        .bind(left_out)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

type Judged = (i64, String, Option<String>);

async fn judged(persist: &PersistHandle) -> anyhow::Result<Vec<Judged>> {
    Ok(sqlx::query_as(
        "SELECT b.id, s.state, CASE WHEN s.state IN ('unknown', 'taken_back') THEN s.why END
           FROM decisions.blind_checks b
          CROSS JOIN LATERAL decisions.blind_state(b.id) s
          ORDER BY b.id",
    )
    .fetch_all(persist.pool())
    .await?)
}

const EVERY_REPLY: [(&str, &str); 35] = [
    ("ready", ""),
    ("ready", ""),
    ("unknown", "not_an_answer"),
    ("unknown", "more_than_the_answer"),
    ("unknown", "more_than_the_answer"),
    ("unknown", "more_than_the_answer"),
    ("unknown", "pasted"),
    ("unknown", "more_than_the_answer"),
    ("waiting", ""),
    ("unknown", "not_an_answer"),
    ("unknown", "author_unknown"),
    ("unknown", "author_unknown"),
    ("unknown", "author_unknown"),
    ("unknown", "author_unknown"),
    ("waiting", ""),
    ("closed", ""),
    ("closed", ""),
    ("unknown", "before_the_page_opened"),
    ("unknown", "before_the_page_opened"),
    ("waiting", ""),
    ("closed", ""),
    ("waiting", ""),
    ("unknown", "not_independent"),
    ("ready", ""),
    ("unknown", "not_independent"),
    ("unknown", "not_independent"),
    ("unknown", "answered_twice"),
    ("ready", ""),
    ("ready", ""),
    ("unknown", "not_independent"),
    ("closed", ""),
    ("unknown", "author_unknown"),
    ("closed", ""),
    ("ready", ""),
    ("ready", ""),
];

const DISTURBED: &str = "
    WITH refiled AS (
        UPDATE memory.operator_turns SET opened_by = 'launcher' WHERE id = 1001
    ), reworded AS (
        UPDATE memory.operator_turns SET user_prompt = 'blind check 2: no, but' WHERE id = 1002
    ), moved AS (
        UPDATE memory.operator_turns SET created_at = created_at + interval '1 second' WHERE id = 1024
    ), excluded AS (
        INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
        SELECT session_id, id, 'probe_prompt', 1 FROM memory.operator_turns WHERE id = 1028
    ), answered_again AS (
        INSERT INTO memory.operator_turns
            (id, session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt, created_at)
        OVERRIDING SYSTEM VALUE
        SELECT 3029, session_id, 1, 3029, 3029, 'operator', 'blind check 29: no', created_at + interval '1 minute'
          FROM memory.operator_turns WHERE id = 2029
    )
    INSERT INTO memory.turn_facts
        (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
         prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
         interrupted, close_cause, ended_on, ended_on_version)
    SELECT 3029, session_id, 'b', now(), 3029, 'genuine', 'genuine', 'pending', 'pending', 0, 0,
           false, false, 'next_prompt', 'other', 'v'
      FROM memory.operator_turns WHERE id = 2029";

const PUT_BACK: &str = "
    WITH back AS (
        UPDATE eval.population_exclusions SET withdrawn_at = now() WHERE operator_turn_id = 1028
    )
    UPDATE memory.operator_turns
       SET opened_by = 'operator',
           user_prompt = CASE id WHEN 1002 THEN 'blind check 2: no' ELSE user_prompt END,
           created_at = created_at - CASE id WHEN 1024 THEN interval '1 second' ELSE interval '0' END
     WHERE id IN (1001, 1002, 1024)";

async fn changed(persist: &PersistHandle, how: &'static str) -> anyhow::Result<()> {
    let mut tx = persist.pool().begin().await?;
    without_triggers(&mut tx).await?;
    sqlx::query(how).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn taken_back(persist: &PersistHandle) -> anyhow::Result<Vec<(i64, String)>> {
    let judged = judged(persist).await?.into_iter();
    Ok(judged
        .filter(|(_, state, _)| state == "taken_back")
        .map(|(id, _, why)| (id, why.unwrap_or_default()))
        .collect())
}

async fn key_of(persist: &PersistHandle, check: i64) -> anyhow::Result<Uuid> {
    Ok(
        sqlx::query_scalar("SELECT key FROM decisions.blind_checks WHERE id = $1")
            .bind(check)
            .fetch_one(persist.pool())
            .await?,
    )
}

async fn a_ready_answer_is_stored_once(persist: &PersistHandle) -> anyhow::Result<()> {
    let first = state(persist, key_of(persist, 1).await?).await?;
    let first = first.ok_or_else(|| anyhow::anyhow!("check 1 is gone"))?;
    assert_eq!(
        (
            first.state.as_str(),
            first.answer.as_deref(),
            first.record_id
        ),
        ("stored", Some("yes"), Some(1))
    );
    assert_eq!(store_all_ready(persist).await?, 6);
    assert_eq!(store_all_ready(persist).await?, 0);
    Ok(())
}

async fn an_answer_falls_with_its_proof_and_comes_back_with_it(
    persist: &PersistHandle,
) -> anyhow::Result<()> {
    assert!(taken_back(persist).await?.is_empty());
    changed(persist, DISTURBED).await?;
    let twice = (29, "answered_twice".to_owned());
    let expected = [
        (1, "author_unknown"),
        (2, "not_an_answer"),
        (24, "not_the_same_reply"),
        (28, "author_unknown"),
    ];
    let mut expected: Vec<_> = expected.map(|(id, why)| (id, why.to_owned())).to_vec();
    expected.push(twice.clone());
    assert_eq!(taken_back(persist).await?, expected);
    changed(persist, PUT_BACK).await?;
    assert_eq!(taken_back(persist).await?, [twice]);
    let withdrawn: Vec<i64> = sqlx::query_scalar(
        "SELECT check_id FROM decisions.blind_observations
          WHERE (observation ->> 'withdrawn')::boolean",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(withdrawn, [29]);
    Ok(())
}

async fn a_proof_stands_for_its_own_check_alone(persist: &PersistHandle) -> anyhow::Result<()> {
    let proofs = [
        Some("check:1/turn:1001"),
        Some("check:2/turn:1001"),
        Some("check:1/turn:1002"),
        Some("turn:1001"),
        Some("check:99999999999999999999/turn:1"),
        Some("check:3/turn:1003"),
        Some(""),
        None,
    ];
    let stands: Vec<bool> = sqlx::query_scalar(
        "SELECT decisions.blind_proof_stands(p) FROM unnest($1::text[]) WITH ORDINALITY AS x(p, n)
          ORDER BY n",
    )
    .bind(proofs.map(|proof| proof.map(str::to_owned)).to_vec())
    .fetch_all(persist.pool())
    .await?;
    assert!(stands[0]);
    assert!(stands[1..].iter().all(|stands| !stands), "{stands:?}");
    Ok(())
}

async fn is_refused(persist: &PersistHandle, change: &'static str) -> bool {
    sqlx::query(change).execute(persist.pool()).await.is_err()
}

async fn a_check_stays_as_it_was_drawn(persist: &PersistHandle) {
    let other_words = "UPDATE decisions.blind_checks SET offered = '[1, 2]' WHERE id = 1";
    assert!(is_refused(persist, other_words).await);
    let other_session =
        "UPDATE decisions.blind_checks SET session_id = session_id + 1 WHERE id = 3";
    assert!(is_refused(persist, other_session).await);
    let other_answer = "UPDATE decisions.blind_checks SET answer = 'false' WHERE id = 1";
    assert!(is_refused(persist, other_answer).await);
    let opened_later = "UPDATE decisions.blind_checks SET opened_at = now() WHERE id = 3";
    assert!(is_refused(persist, opened_later).await);
}

#[tokio::test]
async fn a_reply_counts_only_while_everything_proves_it() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    with_the_replies(&persist).await?;
    let found = judged(&persist).await?;
    assert_eq!(found.len(), EVERY_REPLY.len());
    for ((id, state, why), expected) in found.iter().zip(EVERY_REPLY) {
        let given = (state.as_str(), why.as_deref().unwrap_or_default());
        assert_eq!(given, expected, "check {id}");
    }
    assert!(open(&persist, key_of(&persist, 19).await?).await?.is_some());
    assert!(
        open(&persist, key_of(&persist, 33).await?).await?.is_none(),
        "the decision of an excluded turn was shown"
    );
    a_ready_answer_is_stored_once(&persist).await?;
    an_answer_falls_with_its_proof_and_comes_back_with_it(&persist).await?;
    a_proof_stands_for_its_own_check_alone(&persist).await?;
    a_check_stays_as_it_was_drawn(&persist).await;
    persist.pool().close().await;
    db.cleanup().await
}
