use chrono::{Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::review::{Cause, Refused, Review, Verdict};
use super::{RecordsQuery, Show};
use crate::llm::decisions::outcome_sync_support_tests::{Env, NewRecord};
use crate::llm::decisions::store;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_named_machine};

const POINT: &str = "mail_reply_link";
const OURS: &str = "local/small-1";

async fn answered(env: &Env, model: &str, outcome: &str, took: i32) -> anyhow::Result<i64> {
    let id = env.record(NewRecord::new(POINT, "chosen")).await?;
    sqlx::query(
        "UPDATE decisions.records
            SET model_requested = $2, served_model = $2, outcome = $3, latency_ms = $4,
                question_set = 'mail_reply_link_v1',
                applied = CASE WHEN $3 = 'ok' THEN applied END,
                questions = jsonb_build_object('which', jsonb_build_object(
                    'type', 'choice', 'instructions', 'Which one?',
                    'criteria', jsonb_build_object('m1', 'the first', 'none', 'none of them'))),
                answers = jsonb_build_object('which', jsonb_build_object(
                    'type', 'choice', 'choice', 'm1',
                    'probabilities', jsonb_build_object('m1', 0.9, 'none', 0.1)))
          WHERE id = $1",
    )
    .bind(id)
    .bind(model)
    .bind(outcome)
    .bind(took)
    .execute(env.handle.pool())
    .await?;
    Ok(id)
}

async fn labelled(env: &Env, record: i64, label: &str, source: &str) -> anyhow::Result<()> {
    store(&env.handle)
        .insert_decision_outcome(record, label, source, &json!({}))
        .await?;
    Ok(())
}

async fn traced(env: &Env, record: i64, item: &str) -> anyhow::Result<()> {
    let opportunity = Uuid::new_v4();
    let attempt = Uuid::new_v4();
    sqlx::query(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                 (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
             VALUES ($1, $2, 'mail_reply_link_v1', $5, $5, 'eligible', now(), now()) RETURNING id),
         facts AS (
             INSERT INTO decisions.snapshots (opportunity_id, state_hash, missing, cut)
             SELECT id, 'h', '{the sender}', '{messages after 40}' FROM due),
         tried AS (
             INSERT INTO decisions.attempts
                 (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, record_id,
                  asked_at, took_ms)
             SELECT $3, id, 'active', 'fresh', 'answered', 'local/small-1', 'r1', $4, now(), 740
               FROM due)
         INSERT INTO decisions.items
             (opportunity_id, question_key, axis, item_key, position, target_type, left_out_by, score)
         SELECT id, q.key, 'which', $5 || q.tail, q.place, 'choice', q.by, q.score
           FROM due, (VALUES ('which', '', 0, NULL, NULL),
                             ('which_2', '/old', 1, 'too_old', 0.2::float8))
                AS q(key, tail, place, by, score)",
    )
    .bind(opportunity)
    .bind(POINT)
    .bind(attempt)
    .bind(record)
    .bind(item)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(
        "WITH it AS (SELECT id, opportunity_id FROM decisions.items WHERE opportunity_id = $1 AND left_out_by IS NULL),
         said AS (
             INSERT INTO decisions.attempt_answers
                 (attempt_id, item_id, opportunity_id, method, decides, answer, probability)
             SELECT $2, id, opportunity_id, 'local_model', true, 'm1', 0.9 FROM it)
         INSERT INTO decisions.effects
             (attempt_id, item_id, opportunity_id, consumer, action, effective, overridden_by,
              destination, status, receipt, decided_at, delivered_at, deliveries)
         SELECT $2, id, opportunity_id, 'mail', 'linked', '\"none\"'::jsonb, 'explicit_reference',
                'message:7', 'delivered', 'message:7', now(), now(), 1 FROM it",
    )
    .bind(opportunity)
    .bind(attempt)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

async fn proven(env: &Env, item: &str, target: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.learning_sources (point, source, version, writer, role, observes, reason)
         VALUES ($1, 'explicit_parent', 1, 'session', 'fit', 'the parent the reply names', 'a test')
         ON CONFLICT DO NOTHING",
    )
    .bind(POINT)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO decisions.learning_examples
             (point, variant, axis, item_key, group_key, decided_at, available_at, features, target,
              incumbent, writer, source, source_key, revision)
         VALUES ($1, 'mail_reply_link_v1', 'which', $2, $2, now(), now(), '{}', $3, 'm1', 'session',
                 'explicit_parent', $2, 1)",
    )
    .bind(POINT)
    .bind(item)
    .bind(target)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_points_figures_keep_proof_clues_and_agreement_apart() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let since = Utc::now() - Duration::days(1);
    let old = answered(&env, "typesafe/jev-1.14", "ok", 9_000).await?;
    let clue = answered(&env, OURS, "ok", 200).await?;
    let late = answered(&env, OURS, "timeout", 2_500).await?;
    let wrong = answered(&env, OURS, "ok", 400).await?;
    let unsent = answered(&env, OURS, "schema_error", 0).await?;
    labelled(&env, old, "right", "second_answer").await?;
    labelled(&env, clue, "right", "asker_followed_up").await?;
    labelled(&env, clue, "wrong", "second_answer").await?;
    traced(&env, wrong, "message:9").await?;
    proven(&env, "message:9", "none").await?;

    let db = store(&env.handle);
    let newest = db.newest_by_point(&[POINT, "gate_blame"]).await?;
    assert_eq!(newest.len(), 1);
    assert_eq!(newest[0].model, OURS);
    let volume = db.volume_by_point(since, &newest).await?;
    assert_eq!(
        (
            volume[0].asked,
            volume[0].answered,
            volume[0].timeouts,
            volume[0].errors
        ),
        (5, 3, 1, 1)
    );
    assert_eq!((volume[0].timed, volume[0].p50_ms), (3, Some(400.0)));

    let mut shares: Vec<(String, i64, i64)> = db
        .label_shares(since, &[POINT])
        .await?
        .into_iter()
        .map(|s| (s.kind, s.right, s.total))
        .collect();
    shares.sort();
    assert_eq!(
        shares,
        vec![("claude".to_owned(), 1, 2), ("partial".to_owned(), 1, 1)]
    );
    let learning = db.learning_by_point(since, &[POINT, "gate_blame"]).await?;
    let mail = learning.iter().find(|l| l.point == POINT);
    assert_eq!(
        mail.map(|l| (l.examples, l.groups, l.checked, l.right)),
        Some((1, 1, 1, 0))
    );
    assert!(
        learning
            .iter()
            .any(|l| l.point == "gate_blame" && l.examples == 0)
    );

    let replaced = db
        .questions_of(POINT, &["mail_reply_link_v9"], since)
        .await?;
    let names: Vec<&str> = replaced.iter().map(|q| q.question_set.as_str()).collect();
    assert_eq!(names, vec!["mail_reply_link_v1"]);
    let from = &replaced[0];
    assert_eq!((from.record_id, from.text_held.as_deref()), (wrong, None));
    let soon = Utc::now() + Duration::hours(1);
    assert!(db.questions_of(POINT, &[], soon).await?.is_empty());

    let traced = db.traced_by_point(since, &[POINT]).await?;
    assert_eq!(traced.due.iter().map(|d| d.times).sum::<i64>(), 1);
    assert_eq!(traced.attempts[0].p50_ms, Some(740.0));
    assert_eq!(
        (traced.effects[0].delivered, traced.effects[0].overridden),
        (1, 1)
    );

    let listed = |show| {
        let query = RecordsQuery {
            point: POINT,
            since,
            before: None,
            show,
            limit: 50,
        };
        async move {
            let rows = db.records_of(query).await?;
            anyhow::Ok(
                rows.into_iter()
                    .map(|r| (r.id, r.proven, r.label_right))
                    .collect::<Vec<_>>(),
            )
        }
    };
    assert_eq!(
        listed(Show::Failed).await?,
        vec![(unsent, false, None), (late, false, None)]
    );
    assert_eq!(
        listed(Show::Wrong).await?,
        vec![(wrong, true, Some(false)), (clue, false, Some(false))]
    );
    assert!(listed(Show::Unlabelled).await?.is_empty());
    assert_eq!(listed(Show::All).await?.len(), 5);
    env.finish().await
}

fn review(value: Verdict) -> Review {
    Review {
        question_key: "which".to_owned(),
        verdict: value,
        cause: Cause::MissingEvidence,
        remedy: Some("  the sender is in the facts now ".to_owned()),
    }
}

#[tokio::test]
async fn a_decision_shows_its_trace_and_a_review_that_never_counts_as_proof() -> anyhow::Result<()>
{
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let db = store(&env.handle);
    let record = answered(&env, OURS, "ok", 400).await?;
    traced(&env, record, "message:9").await?;
    proven(&env, "message:9", "none").await?;

    let trace = db
        .trace_of_record(record)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no trace"))?;
    assert_eq!(trace.missing, vec!["the sender"]);
    assert_eq!(trace.cut, vec!["messages after 40"]);
    assert_eq!(trace.items.len(), 2);
    assert_eq!(trace.items[1].left_out_by.as_deref(), Some("too_old"));
    let asked = &trace.items[0];
    assert_eq!(asked.answers[0].answer.as_deref(), Some("m1"));
    assert_eq!(asked.uses[0].effective, Some(json!("none")));
    assert_eq!(asked.uses[0].receipt.as_deref(), Some("message:7"));
    assert_eq!(asked.later.len(), 1);
    assert!(asked.later[0].proven);

    let via = json!({ "origin": "http://localhost:9990" });
    let answer = Value::String("m1".to_owned());
    let unknown = review(Verdict::Corrected("m9".to_owned()));
    assert!(matches!(
        db.review_decision(record, &unknown, &answer, &via).await?,
        Err(Refused::NotAnAnswer { .. })
    ));
    assert_eq!(
        db.review_decision(
            record + 1_000,
            &review(Verdict::Excluded("m1".to_owned())),
            &answer,
            &via
        )
        .await?,
        Err(Refused::NoRecord(record + 1_000))
    );
    let excluded = review(Verdict::Excluded("m1".to_owned()));
    assert_eq!(
        db.review_decision(record, &excluded, &answer, &via).await?,
        Ok(true)
    );
    let corrected = review(Verdict::Corrected("none".to_owned()));
    assert_eq!(
        db.review_decision(record, &corrected, &answer, &via)
            .await?,
        Ok(true)
    );

    let kept = db.reviews_of(POINT, Some(record)).await?;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].state.as_str(), kept[0].value.as_str()),
        ("settled", "none")
    );
    assert_eq!(
        kept[0].remedy.as_deref(),
        Some("the sender is in the facts now")
    );
    assert!(kept[0].assisted && kept[0].reviewer.is_none());
    let proof: i64 = sqlx::query_scalar("SELECT count(*) FROM decisions.resolved_evidence")
        .fetch_one(env.handle.pool())
        .await?;
    assert_eq!(proof, 0);

    assert!(db.withdraw_review(POINT, record, "which").await?);
    assert!(!db.withdraw_review(POINT, record, "which").await?);
    assert!(db.reviews_of(POINT, None).await?.is_empty());
    env.finish().await
}

#[tokio::test]
async fn trainings_of_the_model_come_newest_first_with_the_name_of_their_machine()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let trainer = seed_named_machine(persist.pool(), Uuid::new_v4(), "the-trainer").await?;
    sqlx::query(
        "INSERT INTO decisions.model_runs
                (name, went, why, examples, scores, questions, started_at, finished_at, machine_uuid)
         VALUES (NULL, 'failed', 'cut off', '{}', '{}', '[]', NULL, '2026-12-28T01:00:00Z', NULL),
                (NULL, 'failed', 'out of memory', '{}', '{}', '[]', NULL, '2026-12-29T01:00:00Z', NULL),
                ('a-model-1', 'live', NULL, '{\"kept\": 3}', '{\"after_test\": {\"right\": 12}}',
                 '[{\"set\": \"test\"}]', '2026-12-30T20:05:00Z', '2026-12-30T21:05:00Z', $1)",
    )
    .bind(trainer)
    .execute(persist.pool())
    .await?;
    let runs = store(&persist).model_runs(2).await?;
    let first = runs.first().map_or(0, |run| run.id);
    assert_eq!(
        json!(runs),
        json!([{
            "id": first, "name": "a-model-1", "went": "live", "why": null,
            "examples": {"kept": 3}, "scores": {"after_test": {"right": 12}},
            "questions": [{"set": "test"}], "started_at": "2026-12-30T20:05:00Z",
            "finished_at": "2026-12-30T21:05:00Z", "machine": "the-trainer"
        }, {
            "id": first - 1, "name": null, "went": "failed", "why": "out of memory", "examples": {},
            "scores": {}, "questions": [], "started_at": null,
            "finished_at": "2026-12-29T01:00:00Z", "machine": null
        }])
    );
    persist.pool().close().await;
    db.cleanup().await
}
