use crate::store::persistence::launch_repo::LaunchPersist as _;
use uuid::Uuid;

use super::roster_side_call::RosterWindow;
use crate::session_state::actors::PEOPLE_SEATS_AND_CODEX;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_session_turns,
};

const WINDOW: RosterWindow = RosterWindow {
    lookback_hours: 1,
    settle_secs: 0,
    min_gap_minutes: 0,
    limit: 1000,
    kinds: PEOPLE_SEATS_AND_CODEX,
};

#[tokio::test]
async fn roster_candidates_skip_print_sessions() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let handle = db.persist().await?;
    let pool = handle.pool();
    let project = seed_project(pool, "/srv/roster-kind").await?;
    let interactive = Uuid::new_v4();
    let print = Uuid::new_v4();
    let ids: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
         SELECT u, $3, now(), now(), k, r
           FROM unnest($1::uuid[], $2::text[], $4::text[]) AS s(u, k, r)
         RETURNING id",
    )
    .bind(vec![interactive, print])
    .bind(vec!["interactive", "print"])
    .bind(project)
    .bind(vec!["entrypoint_cli", "entrypoint_sdk"])
    .fetch_all(pool)
    .await?;
    assert_eq!(ids.len(), 2);
    seed_session_turns(pool, &interactive.to_string(), project, 1).await?;
    seed_session_turns(pool, &print.to_string(), project, 1).await?;

    let found: Vec<Uuid> = handle
        .launch()
        .roster_candidates(WINDOW)
        .await?
        .into_iter()
        .map(|candidate| candidate.session_uuid)
        .collect();

    assert!(found.contains(&interactive), "{found:?}");
    assert!(!found.contains(&print), "{found:?}");
    db.cleanup().await
}
