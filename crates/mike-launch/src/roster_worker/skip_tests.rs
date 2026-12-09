use uuid::Uuid;

use super::{WINDOW, screened};
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_session_turns,
};

#[tokio::test]
async fn roster_side_call_skips_ended_session() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let handle = db.persist().await?;
    let pool = handle.pool();
    let project = seed_project(pool, "/srv/roster-ended").await?;
    let live = Uuid::new_v4();
    let ended = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, first_seen, last_seen, kind, kind_rule, ended_at, ended_reason)
         SELECT u, $3, now() - interval '2 hours', now() - interval '1 hour', 'interactive',
                'entrypoint_cli', e, CASE WHEN e IS NULL THEN NULL ELSE 'released' END
           FROM unnest($1::uuid[], $2::timestamptz[]) AS s(u, e)",
    )
    .bind(vec![live, ended])
    .bind(vec![None, Some(chrono::Utc::now())])
    .bind(project)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &live.to_string(), project, 1).await?;
    seed_session_turns(pool, &ended.to_string(), project, 1).await?;

    let candidates = handle.launch().roster_candidates(WINDOW_FOR_TEST).await?;
    let found: Vec<Uuid> = screened(&handle, candidates)
        .await
        .into_iter()
        .map(|candidate| candidate.session_uuid)
        .collect();

    assert!(found.contains(&live), "{found:?}");
    assert!(!found.contains(&ended), "{found:?}");
    db.cleanup().await
}

const WINDOW_FOR_TEST: crate::store::persistence::roster_side_call::RosterWindow =
    crate::store::persistence::roster_side_call::RosterWindow {
        lookback_hours: 1,
        settle_secs: 0,
        min_gap_minutes: 0,
        limit: 1000,
        kinds: WINDOW.kinds,
    };
