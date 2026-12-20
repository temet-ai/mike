use super::recovery::make_due;
use super::*;

const STEPS: &str = "fleet_steerer";

async fn requests(fx: &Fixture, session: Uuid, count: i64) -> anyhow::Result<Vec<i64>> {
    let pool = fx.persist.pool();
    seed_session_turns(pool, &session.to_string(), fx.project, count).await?;
    Ok(sqlx::query_scalar(
        "SELECT r.id FROM requests.requests r JOIN sessions.sessions s ON s.id=r.session_id
          WHERE s.session_uuid=$1 ORDER BY r.id DESC LIMIT $2",
    )
    .bind(session)
    .bind(count)
    .fetch_all(pool)
    .await?
    .into_iter()
    .rev()
    .collect())
}

async fn queue(fx: &Fixture, sid: i64, request: i64, event: &str) -> anyhow::Result<()> {
    sqlx::query("SELECT state.queue_session_input($1,$2,$4,$3,NULL,$3,now()-interval '1 second')")
        .bind(sid)
        .bind(STEPS)
        .bind(request)
        .bind(event)
        .execute(fx.persist.pool())
        .await?;
    Ok(())
}

async fn completed_ago(fx: &Fixture, requests: &[i64], minutes: i32) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE requests.requests SET completed_at=now()-make_interval(mins=>$2) WHERE id=ANY($1)",
    )
    .bind(requests)
    .bind(minutes)
    .execute(fx.persist.pool())
    .await?;
    Ok(())
}

async fn turn_for(fx: &Fixture, request: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE requests.requests SET operator_turn_id=
            (SELECT id FROM memory.operator_turns WHERE start_request_id=$1) WHERE id=$1",
    )
    .bind(request)
    .execute(fx.persist.pool())
    .await?;
    Ok(())
}

async fn results(fx: &Fixture, sid: i64) -> anyhow::Result<Vec<Option<String>>> {
    Ok(sqlx::query_scalar(
        "SELECT CASE WHEN i.completed_at IS NOT NULL THEN i.result END
           FROM state.session_inputs i JOIN state.session_work w ON w.id=i.work_id
          WHERE w.session_id=$1 AND w.actor_kind=$2 ORDER BY i.id",
    )
    .bind(sid)
    .bind(STEPS)
    .fetch_all(fx.persist.pool())
    .await?)
}

async fn sweeping_worker(fx: &Fixture) -> anyhow::Result<Worker> {
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    Ok(Worker {
        bundles: Default::default(),
        swept: Default::default(),
        actor: Actor::Steer,
        state: AppState::new(config).await?,
        db: fx.persist.clone(),
    })
}

#[tokio::test]
async fn a_step_without_a_turn_ends_and_frees_the_next_step() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let db = &fx.persist;
    let (sid, uuid) = fx.session("interactive").await?;
    let (busy, busy_uuid) = fx.session("interactive").await?;
    let ours = requests(&fx, uuid, 3).await?;
    let theirs = requests(&fx, busy_uuid, 3).await?;
    turn_for(&fx, ours[2]).await?;
    turn_for(&fx, theirs[0]).await?;
    for request in &ours {
        queue(&fx, sid, *request, "response").await?;
    }
    let take = || async {
        db.eval()
            .claim_input(STEPS, fx.executor, Selection::default())
            .await?
            .ok_or_else(|| anyhow::anyhow!("no step was claimed"))
    };
    completed_ago(&fx, &ours, 4).await?;
    let tried = take().await?;
    assert_eq!(tried.source_id, ours[0]);
    let waiting = Completion::Wait("awaiting_turn", 30);
    assert!(tried.finish(db, waiting).await?);
    queue(&fx, busy, theirs[0], "response").await?;
    let running = take().await?;
    assert_eq!(running.claim.session_id(), busy);
    queue(&fx, busy, theirs[1], "response").await?;
    queue(&fx, busy, theirs[2], "quiescence").await?;
    completed_ago(&fx, &theirs, 4).await?;

    let early = db.eval().end_turnless_steps(TURN_WAIT_SECS).await?;
    assert_eq!(early, 0);
    assert_eq!(results(&fx, sid).await?, [None, None, None]);

    completed_ago(&fx, &ours, 6).await?;
    completed_ago(&fx, &theirs, 6).await?;
    sweeping_worker(&fx).await?.end_turnless_steps().await;
    let ended = || Some("no_turn".to_owned());
    assert_eq!(results(&fx, sid).await?, [ended(), ended(), None]);
    assert_eq!(results(&fx, busy).await?, [None, ended(), None]);
    let next = take().await?;
    assert_eq!(next.source_id, ours[2]);
    assert!(next.finish(db, Completion::Empty).await?);

    assert!(running.finish(db, Completion::Empty).await?);
    make_due(db, &running).await?;
    let quiet = take().await?;
    assert_eq!((quiet.source_id, &*quiet.event), (theirs[2], "quiescence"));
    assert!(quiet.finish(db, Completion::Empty).await?);
    let settled: Vec<(String, bool)> = sqlx::query_as(
        "SELECT status,processed_generation=pending_generation FROM state.session_work
          WHERE actor_kind=$1",
    )
    .bind(STEPS)
    .fetch_all(db.pool())
    .await?;
    assert_eq!(settled, vec![("waiting".to_owned(), true); 2]);
    fx.db.cleanup().await
}
