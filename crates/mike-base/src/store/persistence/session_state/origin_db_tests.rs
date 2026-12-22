use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::kind_rows::set_kind;
use super::test_rows::{HOUR, session, uuid_of};
use crate::session_state::FirstSight;
use crate::session_state::origin::OriginRule;
use crate::store::persistence::session_tree::tree_fixture::{Fixture, sighting};
use crate::store::persistence::session_tree::{SightedVia, admit};

type Origin = (Option<String>, Option<String>, Option<Value>);

async fn origin_of(pool: &PgPool, session: Uuid) -> anyhow::Result<Origin> {
    Ok(sqlx::query_as(
        "SELECT launcher, launcher_rule, launched_for FROM sessions.sessions
          WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

fn origin(launcher: &str, rule: &str, launched_for: Option<Value>) -> Origin {
    (
        Some(launcher.to_owned()),
        Some(rule.to_owned()),
        launched_for,
    )
}

fn seen(entrypoint: &str) -> FirstSight {
    FirstSight {
        client: Some("claude_code".to_owned()),
        client_version: Some("2.1.400".to_owned()),
        entrypoint: Some(entrypoint.to_owned()),
        ..FirstSight::default()
    }
}

fn stage_header(session: Uuid) -> String {
    format!(
        "launcher=temet_work; issue=temet-ai/mike#629; stage=review; role=reviewer; session={session}"
    )
}

fn stage_origin() -> Origin {
    let launched_for = json!({"issue": "temet-ai/mike#629", "stage": "review", "role": "reviewer"});
    origin("temet_work", "header", Some(launched_for))
}

async fn see(fx: &Fixture, session: Uuid, first: FirstSight) -> anyhow::Result<Origin> {
    let mut conn = fx.handle.pool().acquire().await?;
    let sighting = sighting(fx, session, SightedVia::Capture).with_first_sight(first);
    let admitted = admit(&mut conn, &sighting).await?;
    anyhow::ensure!(admitted.session_id > 0, "the session was not admitted");
    drop(conn);
    origin_of(fx.handle.pool(), session).await
}

async fn launch_row(pool: &PgPool, session: Uuid, run: Option<&str>) -> anyhow::Result<i64> {
    if let Some(run) = run {
        sqlx::query(
            "INSERT INTO launch.runs (run_id, backend) VALUES ($1, 'herdr') ON CONFLICT DO NOTHING",
        )
        .bind(run)
        .execute(pool)
        .await?;
    }
    Ok(sqlx::query_scalar(
        "INSERT INTO launch.launches (session_uuid, backend, folder, run_id, seat)
         VALUES ($1, 'herdr', '/srv/origin', $2, CASE WHEN $2::text IS NOT NULL THEN 'w2' END)
         RETURNING id",
    )
    .bind(session)
    .bind(run)
    .fetch_one(pool)
    .await?)
}

async fn wright_row(pool: &PgPool, session: Uuid) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO wright.investigations (mode, session_uuid, state, host, deadline_at, ended_at)
         VALUES ('investigate', $1, 'finished', 'omit', now(), now())
         RETURNING id",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn first_sight_writes_the_launcher_each_evidence_gives() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();

    let stage = Uuid::new_v4();
    let with_header = FirstSight {
        origin_header: Some(stage_header(stage)),
        ..seen("cli")
    };
    assert_eq!(see(&fx, stage, with_header).await?, stage_origin());

    let seat = Uuid::new_v4();
    launch_row(pool, seat, Some("origin-run")).await?;
    assert_eq!(
        see(&fx, seat, seen("cli")).await?,
        origin(
            "mike_fleet",
            "launch",
            Some(json!({"run_id": "origin-run", "seat": "w2"}))
        )
    );

    let wright = Uuid::new_v4();
    let run = wright_row(pool, wright).await?;
    assert_eq!(
        see(&fx, wright, seen("sdk-cli")).await?,
        origin(
            "mike_job",
            "wright",
            Some(json!({"job": "wright_investigate", "run_id": run.to_string()}))
        )
    );

    let body = json!({"messages": [{"role": "user",
        "content": "Label a new issue of a software project.\nTitle: x"}]});
    let label = FirstSight {
        request_body: Some(body.to_string().into()),
        ..seen("sdk-cli")
    };
    assert_eq!(
        see(&fx, Uuid::new_v4(), label).await?,
        origin("temet_herdr", "prompt", Some(json!({"purpose": "label"})))
    );
    assert_eq!(
        see(&fx, Uuid::new_v4(), seen("sdk-cli")).await?,
        origin("other_program", "entrypoint_sdk", None)
    );
    assert_eq!(
        see(&fx, Uuid::new_v4(), seen("cli")).await?,
        origin("person", "entrypoint_cli", None)
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn later_header_replaces_a_fallback_and_is_then_kept() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let session = Uuid::new_v4();
    assert_eq!(
        see(&fx, session, seen("cli")).await?,
        origin("person", "entrypoint_cli", None)
    );
    let foreign = FirstSight {
        origin_header: Some(stage_header(Uuid::new_v4())),
        ..seen("cli")
    };
    assert_eq!(
        see(&fx, session, foreign).await?,
        origin("person", "entrypoint_cli", None)
    );
    let own = FirstSight {
        origin_header: Some(stage_header(session)),
        ..seen("cli")
    };
    assert_eq!(see(&fx, session, own).await?, stage_origin());

    launch_row(pool, session, Some("late-run")).await?;
    assert_eq!(
        see(&fx, session, seen("sdk-cli")).await?,
        stage_origin(),
        "a lower rule never replaces the header"
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn launcher_sweep_fills_from_launch_wright_cwd_and_kind_rule() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let mut expected = Vec::new();

    let spawned = session(pool, fx.sentinel, HOUR).await?;
    let launch = launch_row(pool, uuid_of(pool, spawned).await?, None).await?;
    let spawn = origin("mike_spawn", "launch", Some(json!({"launch_id": launch})));
    expected.push((spawned, spawn));

    let wright = session(pool, fx.sentinel, HOUR).await?;
    let run = wright_row(pool, uuid_of(pool, wright).await?).await?;
    let job = json!({"job": "wright_investigate", "run_id": run.to_string()});
    expected.push((wright, origin("mike_job", "wright", Some(job))));

    let staged = session(pool, fx.sentinel, HOUR).await?;
    sqlx::query("UPDATE sessions.sessions SET cwd = '/srv/mike/.temet/worktrees/a' WHERE id = $1")
        .bind(staged)
        .execute(pool)
        .await?;
    expected.push((staged, origin("temet_herdr", "temet_cwd", None)));

    for (kind, rule, launcher, origin_rule) in [
        ("print", "entrypoint_sdk", "other_program", "entrypoint_sdk"),
        ("interactive", "entrypoint_cli", "person", "entrypoint_cli"),
        ("interactive", "flow", "person", "entrypoint_cli"),
    ] {
        let id = session(pool, fx.sentinel, HOUR).await?;
        set_kind(pool, id, kind, rule).await?;
        expected.push((id, origin(launcher, origin_rule, None)));
    }
    let nothing = session(pool, fx.sentinel, HOUR).await?;
    expected.push((nothing, (None, None, None)));

    let pass = fx.handle.sweep_session_state().await?;
    assert_eq!((pass.launchers_filled, pass.launcher_statements), (6, 1));
    for (id, origin) in expected {
        let uuid = uuid_of(pool, id).await?;
        assert_eq!(origin_of(pool, uuid).await?, origin);
    }
    assert_eq!(fx.handle.fill_pending_launchers().await?, (0, 1));
    fx.db.cleanup().await
}

#[tokio::test]
async fn launcher_sweep_pass_continues_below_a_full_batch() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let inserted = sqlx::query(
        "INSERT INTO sessions.sessions
                (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
         SELECT gen_random_uuid(), $1, now(), now(), 'interactive', 'entrypoint_cli'
           FROM generate_series(1, 1200)",
    )
    .bind(fx.sentinel)
    .execute(fx.handle.pool())
    .await?;
    assert_eq!(inserted.rows_affected(), 1200);
    assert_eq!(fx.handle.fill_pending_launchers().await?, (1200, 3));
    fx.db.cleanup().await
}

#[tokio::test]
async fn launcher_rule_supersedes_sql_matches_rust() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let names: Vec<&str> = OriginRule::ALL.iter().map(|rule| rule.as_str()).collect();
    let rows: Vec<(String, Option<String>, bool, i32)> = sqlx::query_as(
        "SELECT n, o, sessions.launcher_rule_supersedes(n, o), sessions.launcher_rule_rank(n)
           FROM unnest($1::text[]) n
          CROSS JOIN (SELECT unnest($1::text[]) UNION ALL SELECT NULL) olds(o)",
    )
    .bind(&names)
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(rows.len(), names.len() * (names.len() + 1));
    for (new, old, supersedes, rank) in rows {
        let Some(rule) = OriginRule::parse(&new) else {
            anyhow::bail!("{new} is not a rule");
        };
        let stored = old.as_deref().and_then(OriginRule::parse);
        assert_eq!(supersedes, rule.supersedes(stored), "{new} over {old:?}");
        assert_eq!(rank, i32::from(rule.rank()), "{new}");
    }
    fx.db.cleanup().await
}
