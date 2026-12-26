use super::kind_rows::{genuine_turn_row, judge_eligible, kind, kind_of, set_kind};
use super::test_rows::{HOUR, session};
use crate::store::persistence::project_state::fixture::Fixture;

#[tokio::test]
async fn kind_sweep_turn_facts_alone_give_unknown() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let id = session(pool, fx.sentinel, 60 * 24 * HOUR).await?;
    genuine_turn_row(pool, id, fx.sentinel).await?;
    fx.handle.fill_pending_kinds().await?;
    assert_eq!(kind_of(pool, id).await?, kind("unknown", "none"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_skips_sessions_with_a_kind() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let id = session(pool, fx.sentinel, HOUR).await?;
    set_kind(pool, id, "interactive", "entrypoint_cli").await?;
    genuine_turn_row(pool, id, fx.sentinel).await?;
    assert_eq!(fx.handle.fill_pending_kinds().await?, (0, 1));
    assert_eq!(
        kind_of(pool, id).await?,
        kind("interactive", "entrypoint_cli")
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_gives_unknown_when_no_evidence() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let id = session(pool, fx.sentinel, HOUR).await?;
    fx.handle.fill_pending_kinds().await?;
    assert_eq!(kind_of(pool, id).await?, kind("unknown", "none"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_none_rule_with_later_turns_is_not_picked_again() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let id = session(pool, fx.sentinel, HOUR).await?;
    fx.handle.fill_pending_kinds().await?;
    assert_eq!(kind_of(pool, id).await?, kind("unknown", "none"));

    genuine_turn_row(pool, id, fx.sentinel).await?;
    assert!(
        judge_eligible(pool, id).await?,
        "an unknown kind reads as the operator class"
    );
    assert_eq!(fx.handle.fill_pending_kinds().await?, (0, 1));
    assert_eq!(kind_of(pool, id).await?, kind("unknown", "none"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_ignores_a_written_none_row() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let id = session(pool, fx.sentinel, HOUR).await?;
    set_kind(pool, id, "unknown", "none").await?;
    genuine_turn_row(pool, id, fx.sentinel).await?;
    assert_eq!(fx.handle.fill_pending_kinds().await?, (0, 1));
    assert_eq!(kind_of(pool, id).await?, kind("unknown", "none"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_reads_launch_wright_and_cwd() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let template = session(pool, fx.sentinel, HOUR).await?;
    let plain = session(pool, fx.sentinel, HOUR).await?;
    let wright = session(pool, fx.sentinel, HOUR).await?;
    let ask_kit = session(pool, fx.sentinel, HOUR).await?;
    sqlx::query(
        "INSERT INTO launch.launches (session_uuid, backend, folder, seat, run_id)
         SELECT s.session_uuid, 'herdr', '/srv/kind', l.seat, NULL
           FROM unnest($1::bigint[], $2::text[]) AS l(id, seat)
           JOIN sessions.sessions s ON s.id = l.id",
    )
    .bind(vec![template, plain])
    .bind(vec![Some("template-a"), None::<&str>])
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO wright.investigations (mode, session_uuid, state, host, deadline_at, ended_at)
         SELECT 'investigate', session_uuid, 'finished', 'omit', now(), now()
           FROM sessions.sessions WHERE id = $1",
    )
    .bind(wright)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE sessions.sessions SET cwd = '/home/u/.local/state/ask-kit/warm/cwd' WHERE id = $1",
    )
    .bind(ask_kit)
    .execute(pool)
    .await?;

    fx.handle.fill_pending_kinds().await?;

    assert_eq!(
        kind_of(pool, template).await?,
        kind("template", "launch_seat")
    );
    assert_eq!(
        kind_of(pool, plain).await?,
        kind("interactive", "launch_plain")
    );
    assert_eq!(
        kind_of(pool, wright).await?,
        kind("wright_engineer", "wright")
    );
    assert_eq!(
        kind_of(pool, ask_kit).await?,
        kind("ask_kit", "ask_kit_cwd")
    );
    let roles: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT seat_role FROM sessions.sessions WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![template, plain])
    .fetch_all(pool)
    .await?;
    assert_eq!(
        roles,
        [Some("template".to_owned()), Some("plain".to_owned())]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_pass_stops_after_short_batch() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let ids: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT gen_random_uuid(), $1, now(), now() FROM generate_series(1, 1200)
         RETURNING id",
    )
    .bind(fx.sentinel)
    .fetch_all(pool)
    .await?;
    assert_eq!(ids.len(), 1200);
    let before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions.sessions WHERE kind IS NULL")
            .fetch_one(pool)
            .await?;
    assert_eq!(
        before, 1200,
        "the isolated database holds only these sessions"
    );

    assert_eq!(fx.handle.fill_pending_kinds().await?, (1200, 3));

    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions.sessions WHERE id = ANY($1) AND kind IS NULL",
    )
    .bind(&ids)
    .fetch_one(pool)
    .await?;
    assert_eq!(pending, 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn kind_sweep_gives_back_a_session_a_person_kept_typing_in() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let own = "/srv/projects/site";
    let scratch = "/tmp/claude-1000/s/1/try";
    let mut filed = Vec::new();
    let mut folders = Vec::new();
    for (rule, cwd, prompts) in [
        ("jev_probe", own, 3),
        ("jev_probe", own, 2),
        ("jev_probe", scratch, 3),
        ("path", "/home/someone", 1),
        ("path", scratch, 1),
    ] {
        let id = session(pool, fx.sentinel, HOUR).await?;
        set_kind(pool, id, "print", rule).await?;
        for _ in 0..prompts {
            genuine_turn_row(pool, id, fx.sentinel).await?;
        }
        filed.push(id);
        folders.push(cwd);
    }
    sqlx::query(
        "UPDATE sessions.sessions s SET cwd = u.cwd
           FROM unnest($1::bigint[], $2::text[]) AS u(id, cwd)
          WHERE s.id = u.id",
    )
    .bind(&filed)
    .bind(&folders)
    .execute(pool)
    .await?;
    sqlx::query("UPDATE memory.operator_turns SET opened_by = 'operator'")
        .execute(pool)
        .await?;
    assert_eq!(fx.handle.give_back_typed_sessions().await?, 2);
    let given_back = kind("interactive", "probe_rejected");
    assert_eq!(kind_of(pool, filed[0]).await?, given_back);
    assert_eq!(kind_of(pool, filed[1]).await?, kind("print", "jev_probe"));
    assert_eq!(kind_of(pool, filed[2]).await?, kind("print", "jev_probe"));
    assert_eq!(kind_of(pool, filed[3]).await?, given_back);
    assert_eq!(kind_of(pool, filed[4]).await?, kind("print", "path"));
    assert_eq!(fx.handle.give_back_typed_sessions().await?, 0);
    fx.db.cleanup().await
}
