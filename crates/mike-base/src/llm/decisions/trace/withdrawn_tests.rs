use anyhow::Context as _;
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{Stage, asks, stage_of_its_own, yes};
use super::{ItemTrace, SourceRef, Trace};
use super::{settled, withdraw_texts};
use crate::llm::decisions::record::DecisionSubject;
use crate::store::persistence::test_support::{seed_project, seed_session_turns};

pub(super) struct Turns {
    pub session: i64,
    pub ids: Vec<i64>,
}

pub(super) async fn turns(stage: &Stage) -> anyhow::Result<Turns> {
    let uuid = Uuid::new_v4();
    let project = seed_project(stage.persist.pool(), &format!("loan/{uuid}")).await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(stage.persist.pool())
    .await?;
    seed_session_turns(stage.persist.pool(), &uuid.to_string(), project, 2).await?;
    let ids = sqlx::query_scalar(
        "SELECT id FROM memory.operator_turns WHERE session_id = $1 ORDER BY id",
    )
    .bind(session)
    .fetch_all(stage.persist.pool())
    .await?;
    Ok(Turns { session, ids })
}

pub(super) async fn leave_out(
    stage: &Stage,
    session: i64,
    turn: Option<i64>,
) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('loan', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions
                (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, $2, 'scratch_project', id FROM batch",
    )
    .bind(session)
    .bind(turn)
    .execute(stage.persist.pool())
    .await?;
    Ok(())
}

async fn asked_about(stage: &Stage, session: i64, turn: i64) -> anyhow::Result<Uuid> {
    let subject = DecisionSubject {
        session_id: Some(session),
        operator_turn_id: Some(turn),
        ..DecisionSubject::default()
    };
    let state = json!({ "message": format!("private words {turn}") });
    let asked = stage
        .decider("loan")
        .ask("loan_v1", state, asks(&["q"]), subject, json!({}))
        .await;
    settled(&stage.persist).await;
    asked.attempt_id.context("an attempt")
}

async fn everything_kept(stage: &Stage, attempt: Uuid) -> anyhow::Result<(Value, String)> {
    Ok(sqlx::query_as(
        "SELECT jsonb_build_object(
                    'answer', d.answer, 'facts', d.state, 'features', d.features,
                    'hashed', n.state_hash <> '', 'answers', r.answers IS NOT NULL,
                    'withdrawn', n.text_withdrawn_at IS NOT NULL),
                concat(to_jsonb(r), to_jsonb(n), to_jsonb(d), to_jsonb(o), to_jsonb(t))
           FROM decisions.attempts t
           JOIN decisions.opportunities o ON o.id = t.opportunity_id
           JOIN decisions.snapshots n ON n.opportunity_id = o.id
           JOIN decisions.decided_items d ON d.opportunity_id = o.id
           JOIN decisions.records r ON r.id = t.record_id
          WHERE t.id = $1",
    )
    .bind(attempt)
    .fetch_one(stage.persist.pool())
    .await?)
}

#[tokio::test]
async fn a_turn_left_out_later_loses_its_text_and_keeps_what_was_decided() -> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let Turns { session, ids } = turns(&stage).await?;
    let gone = asked_about(&stage, session, ids[0]).await?;
    let elsewhere = turns(&stage).await?;
    let stays = asked_about(&stage, elsewhere.session, elsewhere.ids[0]).await?;
    assert_eq!(withdraw_texts(&stage.persist).await?, 0);
    leave_out(&stage, session, Some(ids[0])).await?;
    assert_eq!(withdraw_texts(&stage.persist).await?, 2);

    let (kept, all) = everything_kept(&stage, gone).await?;
    assert!(
        !all.contains("private words") && !all.contains("Is it so?"),
        "{all}"
    );
    let expected = json!({"answer": "true", "facts": null, "features": {}, "hashed": true,
                          "answers": true, "withdrawn": true});
    assert_eq!(kept, expected);
    let (other, all) = everything_kept(&stage, stays).await?;
    assert!(all.contains("private words"));
    assert_eq!(other["withdrawn"], json!(false));
    assert_eq!(withdraw_texts(&stage.persist).await?, 0, "once is enough");
    Ok(())
}

#[tokio::test]
async fn text_of_a_session_already_left_out_is_not_kept_and_old_records_are_not_touched()
-> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let Turns { session, ids } = turns(&stage).await?;
    let before_the_loan = asked_about(&stage, session, ids[0]).await?;
    sqlx::query("UPDATE decisions.records SET text_on_loan = NULL")
        .execute(stage.persist.pool())
        .await?;
    leave_out(&stage, session, None).await?;
    let attempt = asked_about(&stage, session, ids[1]).await?;
    let (kept, all) = everything_kept(&stage, attempt).await?;
    assert!(!all.contains("private words"), "{all}");
    assert_eq!(kept["withdrawn"], json!(true));

    withdraw_texts(&stage.persist).await?;
    let (_, all) = everything_kept(&stage, before_the_loan).await?;
    assert!(all.contains("private words"), "a capture from before stays");

    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now()")
        .execute(stage.persist.pool())
        .await?;
    asked_about(&stage, session, ids[1]).await?;
    let (kept, _) = everything_kept(&stage, attempt).await?;
    assert_eq!(kept["withdrawn"], json!(false), "it counts again");
    Ok(())
}

#[tokio::test]
async fn text_of_a_turn_that_is_gone_goes_after_a_day() -> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let Turns { session, ids } = turns(&stage).await?;
    let attempt = asked_about(&stage, session, ids[1] + 1_000).await?;
    assert_eq!(withdraw_texts(&stage.persist).await?, 0);
    sqlx::query(
        "WITH asked AS (
             UPDATE decisions.opportunities SET first_asked_at = now() - interval '2 days',
                    known_until = now() - interval '2 days')
         UPDATE decisions.records SET created_at = now() - interval '2 days'",
    )
    .execute(stage.persist.pool())
    .await?;
    assert_eq!(withdraw_texts(&stage.persist).await?, 2);
    let (_, all) = everything_kept(&stage, attempt).await?;
    assert!(!all.contains("private words"), "{all}");
    Ok(())
}

pub(super) async fn lesson_of(stage: &Stage, session: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (kind_id, text, project_id, session_id)
         SELECT k.id, 'a lesson', s.project_id, s.id
           FROM memory.lesson_kinds k, sessions.sessions s WHERE s.id = $1
          ORDER BY k.id LIMIT 1 RETURNING id",
    )
    .bind(session)
    .fetch_one(stage.persist.pool())
    .await?)
}

async fn asked_with(
    stage: &Stage,
    session: i64,
    (kind, id): (&'static str, i64),
) -> anyhow::Result<Uuid> {
    let source = SourceRef {
        kind,
        id: id.to_string(),
        revision: None,
        happened_at: None,
        available_at: None,
    };
    let subject = DecisionSubject {
        session_id: Some(session),
        trace: Trace {
            sources: vec![source],
            ..Trace::default()
        },
        ..DecisionSubject::default()
    };
    let state = json!({ "read": format!("private words of {kind} {id}") });
    let asked = stage
        .decider("loan")
        .ask("loan_v1", state, asks(&["q"]), subject, json!({}))
        .await;
    settled(&stage.persist).await;
    asked.attempt_id.context("an attempt")
}

async fn is_withdrawn(stage: &Stage, attempt: Uuid) -> anyhow::Result<bool> {
    let (kept, all) = everything_kept(stage, attempt).await?;
    let is_empty = !all.contains("private words");
    assert_eq!(kept["withdrawn"], json!(is_empty));
    Ok(is_empty)
}

#[tokio::test]
async fn a_decision_that_only_read_the_turn_left_out_loses_its_text_as_well() -> anyhow::Result<()>
{
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let Turns { session, ids } = turns(&stage).await?;
    let elsewhere = turns(&stage).await?;
    let read_it = asked_with(&stage, elsewhere.session, ("turn", ids[1])).await?;
    let read_another = asked_with(&stage, session, ("turn", ids[0])).await?;
    let does_not_say = asked_with(&stage, session, ("document", 1)).await?;
    let read_all_of_it = asked_with(&stage, elsewhere.session, ("session", session)).await?;

    leave_out(&stage, session, Some(ids[1])).await?;
    withdraw_texts(&stage.persist).await?;
    assert!(is_withdrawn(&stage, read_it).await?);
    assert!(!is_withdrawn(&stage, read_another).await?);
    assert!(is_withdrawn(&stage, does_not_say).await?);
    assert!(is_withdrawn(&stage, read_all_of_it).await?);
    let new_one = asked_with(&stage, elsewhere.session, ("turn", ids[1])).await?;
    assert!(is_withdrawn(&stage, new_one).await?);
    Ok(())
}

#[tokio::test]
async fn a_decision_that_read_a_lesson_of_the_session_left_out_loses_its_text() -> anyhow::Result<()>
{
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let gone = turns(&stage).await?.session;
    let stays = turns(&stage).await?.session;
    let of_gone = lesson_of(&stage, gone).await?;
    let of_stays = lesson_of(&stage, stays).await?;
    let quoted = asked_with(&stage, stays, ("lesson", of_gone)).await?;
    let own = asked_with(&stage, stays, ("lesson", of_stays)).await?;

    leave_out(&stage, gone, None).await?;
    withdraw_texts(&stage.persist).await?;
    assert!(is_withdrawn(&stage, quoted).await?);
    assert!(!is_withdrawn(&stage, own).await?);
    Ok(())
}

async fn supplied_from(stage: &Stage, session: i64, writer: i64) -> anyhow::Result<[i64; 3]> {
    let lesson = lesson_of(stage, writer).await?;
    let thread: i64 = sqlx::query_scalar(
        "WITH thread AS (
             INSERT INTO work.threads (project_id, slug, title, status)
             SELECT project_id, 'thread-' || id, 'a thread', 'active' FROM sessions.sessions WHERE id = $1
             RETURNING id)
         INSERT INTO work.thread_sessions (thread_id, session_uuid)
         SELECT thread.id, s.session_uuid FROM thread, sessions.sessions s WHERE s.id = $1
         RETURNING thread_id",
    )
    .bind(writer)
    .fetch_one(stage.persist.pool())
    .await?;
    let supplied: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, thread_id, card_hash, route, item_text)
         SELECT $1, (SELECT max(id) FROM requests.requests WHERE session_id = $1), g.kind,
                g.lesson, g.thread, g.hash, 'tether', 'text'
           FROM (VALUES (1, 'lesson', $2::bigint, NULL::bigint, NULL),
                        (2, 'card', NULL, $3, 'hash')) AS g (at, kind, lesson, thread, hash)
          ORDER BY g.at RETURNING id",
    )
    .bind(session)
    .bind(lesson)
    .bind(thread)
    .fetch_all(stage.persist.pool())
    .await?;
    Ok([supplied[0], supplied[1], thread])
}

async fn asked_about_item(stage: &Stage, session: i64, item: i64) -> anyhow::Result<Uuid> {
    let key = ItemTrace::of(format!("supplied_item:{item}"));
    let subject = DecisionSubject {
        session_id: Some(session),
        trace: Trace {
            items: [("q".to_owned(), key)].into(),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    };
    let state = json!({ "supplied": format!("private words of {item}") });
    let asked = stage
        .decider("loan")
        .ask("loan_v1", state, asks(&["q"]), subject, json!({}))
        .await;
    settled(&stage.persist).await;
    asked.attempt_id.context("an attempt")
}

#[tokio::test]
async fn a_supplied_item_and_a_thread_count_by_the_session_that_wrote_them() -> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let gone = turns(&stage).await?.session;
    let stays = turns(&stage).await?.session;
    let mut asked = Vec::new();
    for writer in [gone, stays] {
        let [lesson, card, thread] = supplied_from(&stage, stays, writer).await?;
        asked.push([
            asked_about_item(&stage, stays, lesson).await?,
            asked_about_item(&stage, stays, card).await?,
            asked_with(&stage, stays, ("thread", thread)).await?,
        ]);
    }
    leave_out(&stage, gone, None).await?;
    withdraw_texts(&stage.persist).await?;
    let mut lost = Vec::new();
    for attempt in asked.concat() {
        lost.push(is_withdrawn(&stage, attempt).await?);
    }
    assert_eq!(lost, [true, true, true, false, false, false]);
    Ok(())
}

#[tokio::test]
async fn one_turn_left_out_reaches_the_threads_and_skill_drafts_of_its_session()
-> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let gone = turns(&stage).await?;
    let stays = turns(&stage).await?.session;
    let mut asked = Vec::new();
    for writer in [gone.session, stays] {
        let [_, _, thread] = supplied_from(&stage, stays, writer).await?;
        let draft: i64 = sqlx::query_scalar(
            "WITH taught AS (
                 UPDATE memory.lessons l SET source_turn_id = $2
                  WHERE l.session_id = $1 RETURNING l.id, l.project_id)
             INSERT INTO memory.skill_drafts
                    (project_id, folder, lesson_watermark, lesson_ids, model, description, skill_md,
                     reference_files, trigger_queries)
             SELECT project_id, 'skill-' || id, id, ARRAY[id], 'm', 'does it', 'text', '[]', '[]'
               FROM taught RETURNING id",
        )
        .bind(writer)
        .bind((writer == gone.session).then_some(gone.ids[1]))
        .fetch_one(stage.persist.pool())
        .await?;
        asked.push([
            asked_with(&stage, stays, ("thread", thread)).await?,
            asked_with(&stage, stays, ("skill_draft", draft)).await?,
        ]);
    }
    leave_out(&stage, gone.session, Some(gone.ids[1])).await?;
    withdraw_texts(&stage.persist).await?;
    let mut lost = Vec::new();
    for attempt in asked.concat() {
        lost.push(is_withdrawn(&stage, attempt).await?);
    }
    assert_eq!(lost, [true, true, false, false]);
    Ok(())
}
