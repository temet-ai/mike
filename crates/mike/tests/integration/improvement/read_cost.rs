use chrono::{DateTime, Duration, Utc};
use mike::store::persistence::eval_repo::EvalPersist as _;
use mike::store::persistence::improvement::actions::LessonActionRow;
use mike::store::persistence::improvement::effect::ACTION_EFFECT_SQL_VERSION;
use mike::store::persistence::improvement::trend::{WeekApproved, week_ends, weekly_shares};
use serde_json::Value;
use sqlx::PgPool;

use super::{Fixture, fixture};

const LESSON_ACTIONS_SQL: &str =
    include_str!("../../../../mike-features/src/store/persistence/improvement/lesson_actions.sql");

const EVERY_ROLLUP_SQL: &str = "WITH latest AS (
    SELECT DISTINCT ON (dimension_value, population)
           dimension_value, population, k, n, window_start, window_end
      FROM eval.rates
     WHERE family = 'action_effect' AND dimension = 'lesson'
     ORDER BY dimension_value, population, window_end DESC, id DESC
)
SELECT l.id AS lesson_id, l.text, ls.code AS stage, lsrc.code AS source,
       l.created_at, p.project_path,
       bef.k AS k_before, bef.n AS n_before,
       bef.window_start AS window_start_before, bef.window_end AS window_end_before,
       aft.k AS k_after, aft.n AS n_after,
       aft.window_start AS window_start_after, aft.window_end AS window_end_after
  FROM memory.lessons l
  JOIN memory.lesson_stages ls ON ls.id = l.stage_id
  JOIN memory.lesson_sources lsrc ON lsrc.id = l.source_id
  LEFT JOIN projects.projects p ON p.id = l.project_id
  LEFT JOIN latest bef ON bef.dimension_value = l.id::text AND bef.population = 'before'
  LEFT JOIN latest aft ON aft.dimension_value = l.id::text AND aft.population = 'after'
 WHERE lsrc.code IN ('judge', 'directive', 'operator')
   AND (ls.code IN ('daily', 'long_term') OR (ls.code = 'raw' AND lsrc.code = 'operator'))
 ORDER BY l.created_at DESC";

async fn seed_lesson(f: &Fixture, text: &str, age_days: i32) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, source_id, created_at)
         SELECT $1, lk.id, $2, ls.id, lsrc.id, now() - make_interval(days => $3)
           FROM memory.lesson_kinds lk, memory.lesson_stages ls, memory.lesson_sources lsrc
          WHERE lk.code = 'correction' AND ls.code = 'daily' AND lsrc.code = 'judge'
         RETURNING id",
    )
    .bind(f.project_id)
    .bind(text)
    .bind(age_days)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn claim_rollup(pool: &PgPool, days_ago: i32) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of)
         VALUES (current_date - $1, $2, 'manual', now()) RETURNING id",
    )
    .bind(days_ago)
    .bind(ACTION_EFFECT_SQL_VERSION)
    .fetch_one(pool)
    .await?)
}

async fn write_rollup(pool: &PgPool, id: i64, lessons: &[i64], k: i32) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM eval.rates WHERE rollup_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO eval.rates (rollup_id, family, metric, population, scope_kind,
                                 window_start, window_end, window_days, role, axis, class,
                                 dimension, dimension_value, k, n)
         SELECT $1, 'action_effect', 'share', side.population, 'global',
                l.created_at + side.starts, l.created_at + side.starts + interval '14 days',
                14, 'turn_judge', 'reaction', 'corrected', 'lesson', l.id::text, $3, 40
           FROM memory.lessons l
           CROSS JOIN (VALUES ('before', interval '-14 days'), ('after', interval '0 days'))
                AS side(population, starts)
          WHERE l.id = ANY($2)",
    )
    .bind(id)
    .bind(lessons)
    .bind(k)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE eval.rollups SET finished_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn from_every_rollup(f: &Fixture) -> anyhow::Result<Vec<LessonActionRow>> {
    Ok(sqlx::query_as(EVERY_ROLLUP_SQL)
        .fetch_all(f.handle.pool())
        .await?)
}

fn k_before(rows: &[LessonActionRow], lesson: i64) -> Option<i32> {
    rows.iter()
        .find(|r| r.lesson_id == lesson)
        .and_then(|r| r.k_before)
}

#[tokio::test]
async fn lesson_actions_from_the_newest_finished_rollup_equal_a_read_of_every_rollup()
-> anyhow::Result<()> {
    let Some(f) = fixture("improvement-actions-equal").await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    let old = seed_lesson(&f, "run the narrow check first", 40).await?;
    let recent = seed_lesson(&f, "name the file you changed", 20).await?;
    let unmeasured = seed_lesson(&f, "say what is left", 0).await?;
    let first = claim_rollup(pool, 2).await?;
    write_rollup(pool, first, &[old], 9).await?;
    let second = claim_rollup(pool, 1).await?;
    write_rollup(pool, second, &[old, recent], 5).await?;
    claim_rollup(pool, 0).await?;

    let rows = f.handle.eval().list_lesson_actions(None).await?;
    assert_eq!(rows, from_every_rollup(&f).await?);
    assert_eq!(k_before(&rows, old), Some(5));
    assert_eq!(k_before(&rows, recent), Some(5));
    assert!(rows.iter().any(|r| r.lesson_id == unmeasured));
    assert_eq!(k_before(&rows, unmeasured), None);
    assert_eq!(
        f.handle
            .eval()
            .list_lesson_actions(Some(f.project_id))
            .await?,
        rows
    );

    write_rollup(pool, first, &[old, recent], 7).await?;
    let rows = f.handle.eval().list_lesson_actions(None).await?;
    assert_eq!(rows, from_every_rollup(&f).await?);
    assert_eq!(k_before(&rows, old), Some(7));
    Ok(())
}

fn rates_rows_read(node: &Value) -> f64 {
    let number = |key: &str| node.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let own = if node["Relation Name"] == "rates" {
        (number("Actual Rows") + number("Rows Removed by Filter")) * number("Actual Loops")
    } else {
        0.0
    };
    let children = node.get("Plans").and_then(Value::as_array);
    own + children.map_or(0.0, |plans| plans.iter().map(rates_rows_read).sum())
}

#[tokio::test]
async fn lesson_actions_read_the_rows_of_one_rollup_however_many_there_are() -> anyhow::Result<()> {
    let Some(f) = fixture("improvement-actions-cost").await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    let kept = seed_lesson(&f, "run the narrow check first", 40).await?;
    let restored = seed_lesson(&f, "say what is left", 40).await?;
    for days_ago in (2..=20).rev() {
        let id = claim_rollup(pool, days_ago).await?;
        write_rollup(pool, id, &[kept, restored], 9).await?;
    }
    let newest = claim_rollup(pool, 1).await?;
    write_rollup(pool, newest, &[kept], 5).await?;

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await?;
    let sql = LESSON_ACTIONS_SQL.replace("$1", &format!("'{ACTION_EFFECT_SQL_VERSION}'"));
    let plan: Value = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "EXPLAIN (ANALYZE, FORMAT JSON) {sql}"
    )))
    .fetch_one(&mut *tx)
    .await?;
    tx.rollback().await?;
    let read = rates_rows_read(&plan[0]["Plan"]);
    assert!(
        (read - 2.0).abs() < f64::EPSILON,
        "the newest rollup has 2 rows, the query read {read}"
    );

    let rows = f.handle.eval().list_lesson_actions(None).await?;
    assert_eq!(k_before(&rows, kept), Some(5));
    assert_eq!(
        k_before(&rows, restored),
        None,
        "a lesson restored after the newest rollup is not computed until the next one"
    );
    Ok(())
}

async fn seed_judged_turn(
    f: &crate::turn_facts::Fixture,
    request_id: i64,
    at: DateTime<Utc>,
    outcome: &str,
) -> anyhow::Result<()> {
    let at_secs = (at - f.base).num_seconds();
    crate::turn_facts::insert_request(
        f,
        &crate::turn_facts::Req::primary(request_id, at_secs, "does this look right?"),
    )
    .await?;
    let turn = crate::turn_facts::insert_turn(
        f,
        &crate::turn_facts::NewTurn::closed(request_id, request_id, at_secs, at_secs + 5),
    )
    .await?;
    let mut row = crate::turn_facts::sample_row(turn, f.session_id, Utc::now());
    crate::turn_facts::resolve(&mut row);
    mike::store::persistence::dossier_repo::DossierPersist::dossier(&f.handle)
        .upsert_turn_facts(&[row])
        .await?;
    sqlx::query(
        "UPDATE memory.operator_turns
            SET outcome_id = (SELECT id FROM memory.turn_outcomes WHERE code = $2),
                judge_model = 'judge-a', judge_rubric_version = 'r1'
          WHERE id = $1",
    )
    .bind(turn)
    .bind(outcome)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn the_trend_asks_for_no_baseline_and_shows_the_same_weeks() -> anyhow::Result<()> {
    let Some(f) = crate::turn_facts::fixture().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let ends = week_ends(now, 2);
    let turns = [
        (1, "corrected"),
        (2, "accepted"),
        (8, "accepted"),
        (20, "corrected"),
        (30, "accepted"),
    ];
    for (request_id, (days, outcome)) in (96_000_i64..).step_by(10).zip(turns) {
        seed_judged_turn(&f, request_id, ends[1] - Duration::days(days), outcome).await?;
    }

    let with_baseline = f.handle.eval().label_mix_windows(&ends).await?;
    let weeks = f.handle.eval().label_mix_weeks(&ends).await?;
    assert!(with_baseline.iter().any(|r| r.win == "baseline"));
    assert!(weeks.iter().all(|r| r.win == "current"), "{weeks:?}");
    let current: Vec<_> = with_baseline
        .iter()
        .filter(|r| r.win == "current")
        .cloned()
        .collect();
    assert_eq!(weeks, current);

    for (days, stage) in [
        (1, "daily"),
        (2, "long_term"),
        (3, "archived"),
        (9, "daily"),
        (15, "daily"),
    ] {
        sqlx::query(
            "INSERT INTO config.change_log (changed_at, subject_kind, subject_key, op, new_value, via)
             VALUES ($1, 'lesson_decision', '1', 'update', jsonb_build_object('stage', $2::text), 'mike')",
        )
        .bind(ends[1] - Duration::days(days))
        .bind(stage)
        .execute(f.handle.pool())
        .await?;
    }
    let approved =
        [(ends[0], 1), (ends[1], 2)].map(|(week_end, lessons)| WeekApproved { week_end, lessons });

    let shown = f.handle.eval().list_weekly_corrected_share(now, 2).await?;
    assert_eq!(shown, weekly_shares(&ends, &with_baseline, &approved));
    assert_eq!((shown[0].k, shown[0].n), (0, 1));
    assert_eq!((shown[1].k, shown[1].n), (1, 2));
    Ok(())
}
