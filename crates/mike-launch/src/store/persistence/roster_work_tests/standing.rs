use super::*;

const LIVE_WINDOW: RosterWindow = RosterWindow {
    limit: 50,
    ..crate::roster_worker::WINDOW
};

async fn run(fx: &Fixture, session: i64, statement: &'static str) -> anyhow::Result<()> {
    sqlx::query(statement)
        .bind(session)
        .execute(fx.persist.pool())
        .await
        .map_err(|error| anyhow::anyhow!("{statement}: {error}"))?;
    Ok(())
}

#[tokio::test]
async fn roster_ready_is_what_the_claim_takes() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let cases = [
        ("interactive", "SELECT $1::bigint", "ready", None),
        (
            "print",
            "SELECT $1::bigint",
            "left_out",
            Some("session_kind"),
        ),
        (
            "interactive",
            "UPDATE state.session_work SET due_at = now() + interval '1 minute' WHERE session_id = $1",
            "scheduled",
            Some("due_later"),
        ),
        (
            "interactive",
            "UPDATE state.session_work SET input_closed_at = now() WHERE session_id = $1",
            "scheduled",
            Some("settling"),
        ),
        (
            "interactive",
            "UPDATE state.session_work SET input_closed_at = now() - interval '7 hours' WHERE session_id = $1",
            "left_out",
            Some("turn_too_old"),
        ),
        (
            "interactive",
            "UPDATE state.session_work SET attempts = 8 WHERE session_id = $1",
            "left_out",
            Some("attempts_used"),
        ),
        (
            "interactive",
            "UPDATE state.session_work SET due_at = now() + interval '1 minute',
                    retry_reason = 'shared_refusal: rate limited' WHERE session_id = $1",
            "refused",
            Some("call_limit"),
        ),
        (
            "interactive",
            "UPDATE state.session_work SET due_at = now() + interval '30 minutes', attempts = 1,
                    retry_reason = 'timed out' WHERE session_id = $1",
            "waiting",
            Some("retry"),
        ),
        (
            "interactive",
            "UPDATE sessions.sessions SET first_seen = now() - interval '26 hours',
                    last_seen = now() - interval '25 hours' WHERE id = $1",
            "left_out",
            Some("session_quiet"),
        ),
        (
            "interactive",
            "INSERT INTO sessions.session_goals (session_id, goal, set_by, updated_at)
             VALUES ($1, 'by hand', 'operator', now())",
            "left_out",
            Some("set_by_hand"),
        ),
        (
            "interactive",
            "INSERT INTO llm.calls (role, model, outcome, session_id, actor)
             SELECT 'judge_worker', 'test/model', 'ok', $1, 'turn_judge'
               FROM generate_series(1, 500)",
            "refused",
            Some("session_cap"),
        ),
    ];
    let mut expected = Vec::new();
    for (kind, change, standing, held_by) in cases {
        let (session, _) = fx.session("interactive").await?;
        run(
            &fx,
            session,
            "UPDATE state.session_work SET due_at = now() - interval '1 minute',
                    input_closed_at = now() - interval '10 minutes',
                    input_changed_at = now() - interval '10 minutes' WHERE session_id = $1",
        )
        .await?;
        if kind == "print" {
            run(
                &fx,
                session,
                "UPDATE sessions.sessions SET kind = 'print', kind_rule = 'entrypoint_sdk' WHERE id = $1",
            )
            .await?;
        }
        run(&fx, session, change).await?;
        expected.push((session, standing.to_owned(), held_by.map(str::to_owned)));
    }
    let said: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT session_id, standing, held_by FROM state.session_work_standing
          WHERE actor = 'roster_side_call' ORDER BY session_id",
    )
    .fetch_all(fx.persist.pool())
    .await?;
    assert_eq!(said, expected);
    let claimed: Vec<i64> = fx
        .persist
        .launch()
        .claim_roster_work(fx.executor, LIVE_WINDOW)
        .await?
        .iter()
        .map(|job| job.claim.session_id())
        .collect();
    let ready: Vec<i64> = expected
        .iter()
        .filter(|(_, standing, _)| standing == "ready")
        .map(|(session, ..)| *session)
        .collect();
    assert_eq!(claimed, ready);
    fx.db.cleanup().await
}
