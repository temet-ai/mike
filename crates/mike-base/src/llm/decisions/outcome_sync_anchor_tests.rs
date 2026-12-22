use serde_json::{Value, json};

use super::outcome_sync_support_tests::{Env, Turn, pair};

struct Raw<'a> {
    point: &'a str,
    mode: &'a str,
    applied: Option<&'a str>,
    state: Value,
    answers: Option<Value>,
    composed: Option<Value>,
    operator_turn_id: Option<i64>,
}

impl<'a> Raw<'a> {
    fn new(point: &'a str) -> Self {
        Self {
            point,
            mode: "on",
            applied: None,
            state: json!({}),
            answers: None,
            composed: None,
            operator_turn_id: None,
        }
    }
}

async fn insert(env: &Env, raw: Raw<'_>) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar::<_, i64>(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, session_id, operator_turn_id, answers,
              composed, applied)
         VALUES ($1, $2, 'test_v1', 'h', 'typesafe/jev-1.14', $3, '{}'::jsonb, '{}'::jsonb, 'ok',
                 $4, $5, $6, $7, $8)
         RETURNING id",
    )
    .bind(raw.point)
    .bind(raw.mode)
    .bind(raw.state)
    .bind(env.session_id)
    .bind(raw.operator_turn_id)
    .bind(raw.answers)
    .bind(raw.composed)
    .bind(raw.applied)
    .fetch_one(env.handle.pool())
    .await?)
}

fn prod_state(message: &str, chars: usize) -> Value {
    json!({"message": message, "message_chars": chars})
}

fn nudge_answer(noul: f64) -> Option<Value> {
    Some(json!({"only_nudge": {"type": "noul", "noul": noul}}))
}

const LONG: &str = "please rework the parser so that every error carries its position";

async fn prod_record(env: &Env, message: &str, chars: usize, noul: f64) -> anyhow::Result<i64> {
    let mut raw = Raw::new("prod_detect");
    raw.state = prod_state(message, chars);
    raw.answers = nudge_answer(noul);
    insert(env, raw).await
}

#[tokio::test]
async fn prod_detect_is_labelled_only_where_the_message_text_settles_it() -> anyhow::Result<()> {
    let Some(env) = Env::boot(1).await? else {
        return Ok(());
    };
    let turn = env.turns().await?;
    env.set_outcome(turn[0].id, "accepted", "operator").await?;
    let nudge_right = prod_record(&env, "  Continue.\n", 10, 0.9).await?;
    let nudge_wrong = prod_record(&env, "status?", 7, 0.1).await?;
    let content_right = prod_record(&env, LONG, LONG.len(), 0.1).await?;
    let content_wrong = prod_record(&env, LONG, LONG.len(), 0.9).await?;
    let middle = prod_record(&env, "fix the parser please", 21, 0.9).await?;
    let mut shadow = Raw::new("prod_detect");
    shadow.mode = "shadow";
    shadow.state = prod_state("go ahead", 8);
    shadow.answers = nudge_answer(0.8);
    let shadow = insert(&env, shadow).await?;
    let mut chosen = Raw::new("prod_detect");
    chosen.applied = Some("chosen");
    chosen.state = prod_state("fix the parser please", 21);
    chosen.answers = nudge_answer(0.1);
    chosen.operator_turn_id = Some(turn[0].id);
    let chosen = insert(&env, chosen).await?;
    assert_eq!(env.sync().await?, 5);
    let source = "message_anchor";
    assert_eq!(env.labels(nudge_right).await?, vec![pair("right", source)]);
    assert_eq!(env.labels(nudge_wrong).await?, vec![pair("wrong", source)]);
    assert_eq!(
        env.labels(content_right).await?,
        vec![pair("right", source)]
    );
    assert_eq!(
        env.labels(content_wrong).await?,
        vec![pair("wrong", source)]
    );
    assert_eq!(env.labels(shadow).await?, vec![pair("right", source)]);
    assert!(env.labels(middle).await?.is_empty());
    assert!(env.labels(chosen).await?.is_empty());
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

async fn gold(env: &Env, turn: &Turn, axis: &str, label: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO eval.turn_splits (operator_turn_id, split, split_reason)
         VALUES ($1, 'dev', 'hash') ON CONFLICT (operator_turn_id) DO NOTHING",
    )
    .bind(turn.id)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO eval.labels
             (subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis, label,
              tier, method, split, source)
         SELECT 'turn', $1, $1, s.id, s.session_uuid, $2, $3, 'gold', 'operator_click', 'dev', 'spa'
           FROM sessions.sessions s
          WHERE s.id = $4",
    )
    .bind(turn.id)
    .bind(axis)
    .bind(label)
    .bind(env.session_id)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

async fn judge_record(
    env: &Env,
    turn: &Turn,
    reaction: &str,
    delivery: &str,
) -> anyhow::Result<i64> {
    let mut raw = Raw::new("turn_judge");
    raw.applied = Some("sent");
    raw.composed = Some(json!({"verdict": {
        "label": "accepted", "reaction": reaction, "delivery": delivery, "score": 0.9
    }}));
    raw.operator_turn_id = Some(turn.id);
    insert(env, raw).await
}

#[tokio::test]
async fn turn_judge_is_right_only_when_every_gold_axis_matches() -> anyhow::Result<()> {
    let Some(env) = Env::boot(6).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    gold(&env, &turns[0], "reaction", "corrected").await?;
    gold(&env, &turns[0], "delivery", "partial").await?;
    gold(&env, &turns[1], "reaction", "corrected").await?;
    gold(&env, &turns[1], "delivery", "partial").await?;
    gold(&env, &turns[2], "reaction", "accepted").await?;
    gold(&env, &turns[3], "delivery", "shipped").await?;
    gold(&env, &turns[3], "reaction", "accepted").await?;
    gold(&env, &turns[4], "delivery", "not_applicable").await?;
    let both = judge_record(&env, &turns[0], "corrected", "partial").await?;
    let one_off = judge_record(&env, &turns[1], "corrected", "delivered").await?;
    let reaction_only = judge_record(&env, &turns[2], "accepted", "none").await?;
    let reaction_off = judge_record(&env, &turns[3], "corrected", "shipped").await?;
    let unscorable = judge_record(&env, &turns[4], "accepted", "delivered").await?;
    let ungolden = judge_record(&env, &turns[5], "accepted", "delivered").await?;
    let source = "operator_gold_axes";
    assert_eq!(env.sync().await?, 4);
    assert_eq!(env.labels(both).await?, vec![pair("right", source)]);
    assert_eq!(env.labels(one_off).await?, vec![pair("wrong", source)]);
    assert_eq!(
        env.labels(reaction_only).await?,
        vec![pair("right", source)]
    );
    assert_eq!(env.labels(reaction_off).await?, vec![pair("wrong", source)]);
    assert!(env.labels(unscorable).await?.is_empty());
    assert!(env.labels(ungolden).await?.is_empty());
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}
