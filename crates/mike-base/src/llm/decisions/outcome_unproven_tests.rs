use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::outcome_sync_support_tests::{Env, NewRecord, Turn, pair};
use super::weekly::weeks_until;

const UNPROVEN: &str =
    include_str!("../../store/persistence/migrations/20270101012900_labels_nobody_proved.sql");

async fn clicked(env: &Env, turns: &[Turn], reaction: &str) -> anyhow::Result<()> {
    let ids: Vec<i64> = turns.iter().map(|turn| turn.id).collect();
    sqlx::query(
        "INSERT INTO eval.turn_splits (operator_turn_id, split, split_reason)
         SELECT t, 'dev', 'hash' FROM unnest($1::bigint[]) AS t",
    )
    .bind(&ids)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO eval.labels
                (subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis, label,
                 tier, method, split, source, provenance)
         SELECT 'turn', t, t, $2, $3, 'reaction', $4, 'gold', 'operator_click', 'dev', 'spa',
                '{\"review\": {\"blind\": true}}'
           FROM unnest($1::bigint[]) AS t",
    )
    .bind(&ids)
    .bind(env.session_id)
    .bind(env.session_uuid)
    .bind(reaction)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO memory.ask_ledger_entries (session_id, request_id, kind, kind_source, content)
         SELECT session_id, start_request_id, 'correction', 'operator', 'm'
           FROM memory.operator_turns WHERE id = ANY($1)",
    )
    .bind(&ids)
    .execute(env.handle.pool())
    .await?;
    for turn in turns {
        env.set_outcome(turn.id, reaction, "operator").await?;
    }
    Ok(())
}

#[tokio::test]
async fn a_label_clicked_on_the_review_page_labels_no_decision() -> anyhow::Result<()> {
    let Some(env) = Env::boot(2).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    clicked(&env, &turns, "corrected").await?;
    let answers = json!({ format!("turn_{}", turns[0].id): {"choice": "corrected"} });
    let decided = [
        (
            "turn_judge",
            "sent",
            json!({"verdict": {"reaction": "corrected", "delivery": "none"}}),
        ),
        (
            "session_judge",
            "sent",
            json!({"verdict": {"outcome": "failure"}}),
        ),
        (
            "correction_classifier",
            "warned",
            json!({"verdict": {"kind": "correction"}}),
        ),
        ("label_prelabel", "labelled", json!({"answers": answers})),
    ];
    let mut records = Vec::new();
    for (point, applied, composed) in decided {
        let mut record = NewRecord::new(point, applied);
        record.composed = composed;
        record.session_id = Some(env.session_id);
        record.operator_turn_id = Some(turns[0].id);
        record.request_id = Some(turns[0].start_request_id);
        records.push(env.record(record).await?);
    }
    assert_eq!(env.sync().await?, 0);
    for record in records {
        assert!(env.labels(record).await?.is_empty());
    }
    env.finish().await
}

#[tokio::test]
async fn a_label_nobody_can_vouch_for_counts_in_no_rate() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = super::store(&env.handle);
    let alone = env
        .record(NewRecord::new("proposal_order", "ordered"))
        .await?;
    let beside = env
        .record(NewRecord::new("proposal_order", "ordered"))
        .await?;
    for (record, source, label) in [
        (alone, "never_listed", "right"),
        (alone, "operator_proposal_decision", "right"),
        (beside, "never_listed", "right"),
        (beside, "jev_after_stream", "wrong"),
    ] {
        store
            .insert_decision_outcome(record, label, source, &json!({}))
            .await?;
    }
    let since = Utc::now() - Duration::days(1);
    let labelled = store.labelled_decisions(since).await?;
    let rights: Vec<bool> = labelled.iter().map(|one| one.is_right).collect();
    assert_eq!(rights, [false], "only the label somebody gave");
    let counts = store.decision_point_counts(since).await?;
    assert_eq!((counts[0].labelled, counts[0].labelled_last_7d), (1, 1));
    let weekly = store.weekly_answers(&weeks_until(Utc::now())).await?;
    let week = &weekly[0];
    assert_eq!((week.labelled_right, week.labelled), (0, 1));
    assert_eq!((week.checked, week.events.0.total), (0, 0));
    assert_eq!(week.writers.get("unknown"), Some(&2), "it is still shown");
    env.finish().await
}

#[tokio::test]
async fn a_label_called_the_operators_without_proof_loses_the_name_and_nothing_else()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let record = env.record(NewRecord::new("topic_assign", "chosen")).await?;
    sqlx::query(
        "INSERT INTO decisions.outcomes (record_id, label, label_source, writer, evidence)
         SELECT $1, label, source, writer, evidence
           FROM (VALUES ('right', 'operator_gold_axes', 'operator', '{\"turn\": 7}'::jsonb),
                        ('wrong', 'lesson_operator_verdict', 'operator', '{}'),
                        ('right', 'lesson_operator_verdict', 'silence', '{}'),
                        ('right', 'second_answer', 'claude', '{}'),
                        ('right', 'typed_by_the_operator', 'operator', '{}'))
                AS l(label, source, writer, evidence)",
    )
    .bind(record)
    .execute(env.handle.pool())
    .await?;
    let start = UNPROVEN.find("UPDATE decisions.outcomes");
    let rewrite = start.and_then(|at| UNPROVEN[at..].split(';').next());
    let rewrite = rewrite.ok_or_else(|| anyhow::anyhow!("the migration changes no label"))?;
    sqlx::query(rewrite).execute(env.handle.pool()).await?;
    let labels: Vec<(String, String, String, Value)> = sqlx::query_as(
        "SELECT label_source, label, writer, evidence
           FROM decisions.outcomes WHERE record_id = $1 ORDER BY id",
    )
    .bind(record)
    .fetch_all(env.handle.pool())
    .await?;
    let row = |source: &str, label: &str, writer: &str, evidence: Value| {
        let (label, source) = pair(label, source);
        (source, label, writer.to_owned(), evidence)
    };
    let claimed = json!({"claimed_writer": "operator"});
    assert_eq!(
        labels,
        [
            row(
                "operator_gold_axes",
                "right",
                "unknown",
                json!({"turn": 7, "claimed_writer": "operator"})
            ),
            row("lesson_operator_verdict", "wrong", "unknown", claimed),
            row("lesson_operator_verdict", "right", "silence", json!({})),
            row("second_answer", "right", "claude", json!({})),
            row("typed_by_the_operator", "right", "operator", json!({})),
        ]
    );
    env.finish().await
}

#[tokio::test]
async fn no_label_source_is_the_operators_by_its_name_alone() -> anyhow::Result<()> {
    let Some(env) = Env::boot_shared().await? else {
        return Ok(());
    };
    let claimed: Vec<String> = sqlx::query_scalar(
        "SELECT label_source FROM decisions.label_writers WHERE writer = 'operator'",
    )
    .fetch_all(env.handle.pool())
    .await?;
    assert!(
        claimed.is_empty(),
        "say in the migration what proves that the operator gave these: {claimed:?}"
    );
    env.finish().await
}

#[tokio::test]
async fn a_review_label_counts_only_where_the_operator_typed_the_words_it_quotes()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(2).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    let (typed, by_a_program) = (turns[0].id, turns[1].id);
    sqlx::query(
        "WITH opened AS (
             UPDATE memory.operator_turns
                SET opened_by = CASE WHEN id = $1 THEN 'operator' ELSE 'launcher' END
              WHERE id IN ($1, $2)),
         prompts AS (
             INSERT INTO memory.turn_facts
                    (operator_turn_id, session_id, builder_version, built_at, max_request_id,
                     prompt_kind, prompt_kind_at_close, next_state, next_state_at_close, text_chars,
                     text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version)
             SELECT id, session_id, 'test', now(), start_request_id, 'genuine', 'genuine', 'pending',
                    'pending', 0, 0, false, false, 'next_prompt', 'none', 'test'
               FROM memory.operator_turns WHERE id IN ($1, $2))
         INSERT INTO eval.turn_splits (operator_turn_id, split, split_reason)
         VALUES ($1, 'dev', 'hash')",
    )
    .bind(typed)
    .bind(by_a_program)
    .execute(env.handle.pool())
    .await?;
    let told = [
        ("gold", "operator_click", typed),
        ("gold", "operator_confirmed_relay", typed),
        ("relayed", "relayed_quote", typed),
        ("relayed", "relayed_quote", by_a_program),
    ];
    let (tiers, methods): (Vec<&str>, Vec<&str>) = told
        .iter()
        .map(|(tier, method, _)| (*tier, *method))
        .unzip();
    let quotes: Vec<i64> = told.iter().map(|(_, _, quote)| *quote).collect();
    sqlx::query(
        "INSERT INTO eval.labels
                (subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis, label,
                 tier, method, split, source, provenance)
         SELECT 'turn', $1, $1, $2, $3, 'reaction', 'corrected', g.tier, g.method, 'dev', 'test',
                jsonb_build_object('quote_turn_id', g.quote)
           FROM unnest($4::text[], $5::text[], $6::bigint[]) AS g(tier, method, quote)",
    )
    .bind(typed)
    .bind(env.session_id)
    .bind(env.session_uuid)
    .bind(&tiers)
    .bind(&methods)
    .bind(&quotes)
    .execute(env.handle.pool())
    .await?;
    let counted: Vec<(String, i64)> = sqlx::query_as(
        "SELECT method, (provenance ->> 'quote_turn_id')::bigint
           FROM eval.counted_labels_as_of('infinity') ORDER BY method",
    )
    .fetch_all(env.handle.pool())
    .await?;
    let shown: i64 = sqlx::query_scalar("SELECT count(*) FROM eval.labels_as_of('infinity')")
        .fetch_one(env.handle.pool())
        .await?;
    let proven = |method: &str| (method.to_owned(), typed);
    assert_eq!(
        counted,
        [proven("operator_confirmed_relay"), proven("relayed_quote")]
    );
    assert_eq!(shown, 4, "every review is still there to be shown");
    env.finish().await
}
