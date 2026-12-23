use chrono::{Duration, Utc};
use mike::store::persistence::cross_session::{ThresholdPassRunWrite, ThresholdWrite};
use mike::store::persistence::steerer_repo::SteererPersist as _;
use serde_json::json;

use crate::turn_facts::{Fixture, NewTurn, Req, fixture, insert_request, insert_turn};

struct Labelled<'a> {
    source: &'a str,
    outcome: &'a str,
    confidence: f64,
}

async fn steerer_id(f: &Fixture, name: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM steering.steerers WHERE name = $1 AND deleted_at IS NULL",
    )
    .bind(name)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn turn(f: &Fixture, start: i64) -> anyhow::Result<i64> {
    insert_request(f, &Req::primary(start, 0, "run the tests")).await?;
    insert_turn(f, &NewTurn::closed(start, start, 0, 30)).await
}

async fn intervention(f: &Fixture, steerer: i64) -> anyhow::Result<uuid::Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO steering.interventions
                (steerer_id, session_id, verdict_id, mode_id, authority_id, uuid, expires_at,
                 payload_text, pushed_at)
         SELECT $1, $2, v.id, m.id, a.id, gen_random_uuid(), now() + interval '10 minutes',
                'a delivered note', now()
           FROM steering.verdicts v CROSS JOIN steering.modes m CROSS JOIN steering.authorities a
          WHERE v.code = 'fired' AND m.code = 'augment' AND a.code = 'redirect'
         RETURNING uuid",
    )
    .bind(steerer)
    .bind(f.session_id)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn labelled_evaluation(
    f: &Fixture,
    steerer: i64,
    turn_id: i64,
    l: &Labelled<'_>,
) -> anyhow::Result<()> {
    let delivered = if l.source == "session_reply" {
        Some(intervention(f, steerer).await?)
    } else {
        None
    };
    sqlx::query(
        "INSERT INTO steering.evaluations
            (steerer_id, session_id, operator_turn_id, status, mode, trigger_point,
             dispatched_at, resolved_at, verdict_json, confidence, outcome_label, label_source,
             labelled_at, label_evidence, intervention_uuid)
         VALUES ($1, $2, $3, 'resolved_correction', 'live', 'turn_end', now(), now(), '{}'::jsonb, $4, $5,
                 $6, now(), '{}'::jsonb, $7)",
    )
    .bind(steerer)
    .bind(f.session_id)
    .bind(turn_id)
    .bind(l.confidence)
    .bind(l.outcome)
    .bind(l.source)
    .bind(delivered)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

fn write(steerer: i64, decision: &str, applied: f32, candidate: Option<f32>) -> ThresholdWrite {
    ThresholdWrite {
        steerer_id: steerer,
        question: "fire".to_owned(),
        scope: "global".to_owned(),
        project_id: None,
        rollup_id: 1,
        rollup_finished_at: Utc::now(),
        window_start: Utc::now() - Duration::days(30),
        window_end: Utc::now(),
        label_basis: "weighted_by_source".to_owned(),
        question_mode: "append".to_owned(),
        threshold_mode: "apply".to_owned(),
        n_labelled: 80,
        precision_bar: 0.75,
        threshold_floor: 0.6,
        threshold_ceiling: 0.95,
        static_threshold: 0.7,
        candidate_threshold: candidate,
        applied_threshold: applied,
        decision: decision.to_owned(),
        detail: json!({"previous_threshold": 0.7, "bins": [], "steerer": "monitor-over-sleep"}),
    }
}

#[tokio::test]
async fn rollup_as_of_skips_a_newer_rollup_with_no_calibration_rows() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let insert_rollup = |days: i32, hours_ago: i32| {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of, finished_at)
             VALUES (current_date - $1, 'jc18-v1', 'manual', now(), now() - make_interval(hours => $2))
             RETURNING id",
        )
        .bind(days)
        .bind(hours_ago)
        .fetch_one(f.handle.pool())
    };
    let calibrated = insert_rollup(2, 30).await?;
    let action_effect_only = insert_rollup(1, 1).await?;
    sqlx::query(
        "INSERT INTO eval.rates (rollup_id, family, metric, population, scope_kind, window_end, role,
                                 axis, class, k, n)
         VALUES ($1, 'steer_calibration', 'fire_rate', 'steerer_evaluations', 'global', now(),
                 'steerer', 'steer_valid', 'refocus', 0, 0),
                ($2, 'action_effect', 'share', 'before', 'global', now(), 'steerer', 'x', 'y', 0, 0)",
    )
    .bind(calibrated)
    .bind(action_effect_only)
    .execute(f.handle.pool())
    .await?;
    let seen = f.handle.steerer().rollup_as_of(Utc::now()).await?;
    assert_eq!(seen.map(|r| r.id), Some(calibrated));
    Ok(())
}

#[tokio::test]
async fn fire_bins_group_labels_by_confidence_edge_and_source() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let steerer = steerer_id(&f, "monitor-over-sleep").await?;
    let seeds = [
        ("session_reply", "right", 0.96),
        ("session_reply", "right", 0.97),
        ("session_reply", "wrong", 0.95),
        ("operator", "right", 0.91),
    ];
    for (i, (source, outcome, confidence)) in seeds.iter().enumerate() {
        let t = turn(&f, 200 + i64::try_from(i)?).await?;
        labelled_evaluation(
            &f,
            steerer,
            t,
            &Labelled {
                source,
                outcome,
                confidence: *confidence,
            },
        )
        .await?;
    }
    let bins = f
        .handle
        .steerer()
        .fetch_fire_bins(Utc::now() + Duration::minutes(1))
        .await?;
    let find = |edge: &str, source: &str| {
        bins.iter()
            .find(|b| b.steerer_id == steerer && b.lower_edge == edge && b.label_source == source)
            .map(|b| (b.k, b.n))
    };
    assert_eq!(find("0.95", "session_reply"), Some((2, 3)));
    assert_eq!(find("0.90", "operator"), Some((1, 1)));
    let steerers = f.handle.steerer().fire_steerers().await?;
    assert!(
        steerers
            .iter()
            .any(|s| s.id == steerer && s.name == "monitor-over-sleep")
    );
    Ok(())
}

#[tokio::test]
async fn fire_thresholds_in_force_follow_the_latest_applied_row_per_steerer() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let steerer = steerer_id(&f, "monitor-over-sleep").await?;
    f.handle
        .steerer()
        .insert_threshold_rows(&[write(steerer, "applied", 0.85, Some(0.85))])
        .await?;
    f.handle
        .steerer()
        .insert_threshold_rows(&[write(steerer, "below_bar", 0.85, None)])
        .await?;
    let in_force = f
        .handle
        .steerer()
        .fire_thresholds_in_force(Utc::now() + Duration::minutes(1))
        .await?;
    let mine: Vec<_> = in_force
        .iter()
        .filter(|t| t.steerer_id == steerer)
        .collect();
    assert_eq!(mine.len(), 1);
    assert!((mine[0].applied_threshold - 0.85).abs() < 1e-6);
    assert_eq!(mine[0].question, "fire");
    Ok(())
}

#[tokio::test]
async fn threshold_pass_run_is_recorded_once_per_rollup_and_counts_attempts() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let run = |outcome: &str, rows: i32| ThresholdPassRunWrite {
        rollup_id: 9_001,
        outcome: outcome.to_owned(),
        threshold_mode: "apply".to_owned(),
        rows_written: rows,
        applied: 0,
        n_by_source: json!({"fire": {"session_reply": 2}}),
        detail: json!({}),
    };
    f.handle
        .steerer()
        .record_threshold_pass_run(&run("error", 0))
        .await?;
    f.handle
        .steerer()
        .record_threshold_pass_run(&run("wrote", 276))
        .await?;
    let mine: Vec<(String, i32, i32, serde_json::Value)> = sqlx::query_as(
        "SELECT outcome, attempts, rows_written, n_by_source
           FROM steering.threshold_pass_runs WHERE rollup_id = 9001",
    )
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(
        mine,
        vec![(
            "wrote".to_owned(),
            2,
            276,
            json!({"fire": {"session_reply": 2}})
        )]
    );
    Ok(())
}

#[tokio::test]
async fn threshold_pass_run_rejects_an_unknown_outcome() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let bad = ThresholdPassRunWrite {
        rollup_id: 9_002,
        outcome: "silent".to_owned(),
        threshold_mode: "apply".to_owned(),
        rows_written: 0,
        applied: 0,
        n_by_source: json!({}),
        detail: json!({}),
    };
    assert!(
        f.handle
            .steerer()
            .record_threshold_pass_run(&bad)
            .await
            .is_err()
    );
    Ok(())
}
