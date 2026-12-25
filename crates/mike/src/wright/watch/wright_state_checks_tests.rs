use uuid::Uuid;

use super::fixtures_tests::Db;
use crate::session_state::actors::SESSION_ACTORS;

fn unique(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

async fn machine(db: &Db, name: &str) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name, host_name) VALUES ($1, $2, $2)",
    )
    .bind(machine)
    .bind(name)
    .execute(db.handle.pool())
    .await?;
    Ok(machine)
}

async fn boot(
    db: &Db,
    machine: Uuid,
    beaten_secs_ago: f64,
    known_roles: &[String],
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO state.boots
             (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at, known_roles)
         VALUES ($1, gen_random_uuid(), 'shared', now() - interval '1 hour',
                 now() - make_interval(secs => $2), $3)
         RETURNING id",
    )
    .bind(machine)
    .bind(beaten_secs_ago)
    .bind(known_roles)
    .fetch_one(db.handle.pool())
    .await?)
}

async fn lease(db: &Db, role: &str, machine: Uuid) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.worker_leases (role, machine_uuid, heartbeat_at) VALUES ($1, $2, now())",
    )
    .bind(role)
    .bind(machine)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn alive_loop(db: &Db, machine: Uuid, boot: i64, role: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.workers
             (machine_uuid, worker, role, boot_id, cadence_kind, cadence_secs, record_interval_secs)
         VALUES ($1, $2, $2, $3, 'every', 60, 60)",
    )
    .bind(machine)
    .bind(role)
    .bind(boot)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn capability(
    db: &Db,
    machine: Uuid,
    key: &str,
    ok: bool,
    detail: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO projects.machine_capabilities (machine_uuid, capability, ok, detail)
         VALUES ($1, 'setting:' || $2, $3, $4)",
    )
    .bind(machine)
    .bind(key)
    .bind(ok)
    .bind(detail)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn up_machine_with_role(
    db: &Db,
    role: &str,
    loop_alive: bool,
) -> anyhow::Result<(Uuid, String)> {
    let name = unique("wsc_machine");
    let machine = machine(db, &name).await?;
    let boot = boot(db, machine, 5.0, &[role.to_owned()]).await?;
    lease(db, role, machine).await?;
    if loop_alive {
        alive_loop(db, machine, boot, role).await?;
    }
    Ok((machine, name))
}

fn resources(findings: &[crate::wright::Finding]) -> Vec<String> {
    findings.iter().map(|f| f.resource.clone()).collect()
}

#[tokio::test]
async fn lease_without_live_holder_finds_stopped_role() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let role = unique("wsc_role");
    let (_, holder) = up_machine_with_role(&db, &role, false).await?;

    let findings = db.findings("lease_without_live_holder").await?;
    let Some(found) = findings.iter().find(|f| f.resource == role) else {
        anyhow::bail!("no finding for {role}: {:?}", resources(&findings));
    };
    assert_eq!(found.evidence["status"], "stopped");
    assert_eq!(found.evidence["holder"], holder);
    db.cleanup().await
}

#[tokio::test]
async fn lease_without_live_holder_ignores_a_role_with_a_live_loop() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let role = unique("wsc_role");
    up_machine_with_role(&db, &role, true).await?;

    let findings = db.findings("lease_without_live_holder").await?;
    assert!(
        !resources(&findings).contains(&role),
        "{:?}",
        resources(&findings)
    );
    db.cleanup().await
}

#[tokio::test]
async fn lease_check_reports_expired_ownership_and_preserves_quota_wait() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let role = unique("wsc_role");
    let (holder, _) = up_machine_with_role(&db, &role, true).await?;
    sqlx::query(
        "UPDATE llm.worker_leases SET heartbeat_at = now() - interval '1 hour' WHERE role = $1",
    )
    .bind(&role)
    .execute(db.handle.pool())
    .await?;
    let findings = db.findings("lease_without_live_holder").await?;
    let found = findings
        .iter()
        .find(|f| f.resource == role)
        .ok_or_else(|| anyhow::anyhow!("expired role not reported"))?;
    assert_eq!(found.evidence["status"], "lease_expired");

    sqlx::query("DELETE FROM llm.worker_leases WHERE role = $1")
        .bind(&role)
        .execute(db.handle.pool())
        .await?;
    for (skip, expected) in [
        ("usage_limited", None),
        ("cannot_serve", Some("not_admitted")),
    ] {
        sqlx::query(
            "UPDATE state.workers SET last_skip = $3 WHERE machine_uuid = $1 AND role = $2",
        )
        .bind(holder)
        .bind(&role)
        .bind(skip)
        .execute(db.handle.pool())
        .await?;
        let findings = db.findings("lease_without_live_holder").await?;
        let found = findings.iter().find(|f| f.resource == role);
        assert_eq!(found.and_then(|f| f.evidence["status"].as_str()), expected);
    }
    db.cleanup().await
}

#[tokio::test]
async fn setting_machine_cannot_run_finds_holder() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let key = unique("wsc.setting");
    let role = unique("wsc_role");
    let (broken, name) = up_machine_with_role(&db, &role, true).await?;
    capability(&db, broken, &key, false, &format!("no agy | roles: {role}")).await?;
    let (healthy, _) = up_machine_with_role(&db, &unique("wsc_role"), true).await?;
    capability(&db, healthy, &key, true, "can run | roles: ").await?;

    let findings = db.findings("setting_machine_cannot_run").await?;
    assert!(
        resources(&findings).contains(&format!("{key} on {name}")),
        "{:?}",
        resources(&findings)
    );
    let nobody = db.findings("setting_no_machine_can_run").await?;
    assert!(!resources(&nobody).contains(&format!("{key} on no machine")));
    db.cleanup().await
}

#[tokio::test]
async fn setting_machine_cannot_run_ignores_a_machine_holding_no_needing_role() -> anyhow::Result<()>
{
    let db = Db::boot().await?;
    let key = unique("wsc.setting");
    let (idle, name) = up_machine_with_role(&db, &unique("wsc_role"), true).await?;
    capability(&db, idle, &key, false, "no agy | roles: some_other_role").await?;
    let (healthy, _) = up_machine_with_role(&db, &unique("wsc_role"), true).await?;
    capability(&db, healthy, &key, true, "can run | roles: ").await?;

    let findings = db.findings("setting_machine_cannot_run").await?;
    let found = resources(&findings);
    assert!(!found.contains(&format!("{key} on {name}")), "{found:?}");
    db.cleanup().await
}

#[tokio::test]
async fn setting_no_machine_can_run_finds_setting_no_machine_runs() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let key = unique("wsc.setting");
    for _ in 0..2 {
        let (machine, _) = up_machine_with_role(&db, &unique("wsc_role"), true).await?;
        capability(&db, machine, &key, false, "no agy | roles: ").await?;
    }

    let findings = db.findings("setting_no_machine_can_run").await?;
    let Some(found) = findings
        .iter()
        .find(|f| f.resource == format!("{key} on no machine"))
    else {
        anyhow::bail!("no finding for {key}: {:?}", resources(&findings));
    };
    assert_eq!(found.evidence["machines_reporting"], 2);
    db.cleanup().await
}

async fn ended_session(db: &Db, ended_ago: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, ended_at)
         SELECT gen_random_uuid(), $1, now() - interval '2 days', t.at, t.at
           FROM (SELECT now() - $2::interval AS at) t
         RETURNING id",
    )
    .bind(db.project)
    .bind(ended_ago)
    .fetch_one(db.handle.pool())
    .await?)
}

async fn call(
    db: &Db,
    session: Option<i64>,
    actor: &str,
    created_ago: &str,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, created_at)
         VALUES ('session_judge', 'test/model', 'ok', $1, $2, now() - $3::interval)
         RETURNING id",
    )
    .bind(session)
    .bind(actor)
    .bind(created_ago)
    .fetch_one(db.handle.pool())
    .await?)
}

fn mentions(finding: &crate::wright::Finding, session: i64) -> bool {
    finding.evidence["example_sessions"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id.as_i64() == Some(session)))
}

#[tokio::test]
async fn judged_after_end_finds_late_judge_call() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = ended_session(&db, "5 hours").await?;
    call(&db, Some(session), "session_judge", "1 hour").await?;

    let findings = db.findings("judged_after_end").await?;
    assert!(
        findings
            .iter()
            .any(|f| f.resource == "session_judge" && mentions(f, session)),
        "{findings:?}"
    );
    db.cleanup().await
}

#[tokio::test]
async fn judged_after_end_ignores_a_call_within_the_hour_and_other_actors() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = ended_session(&db, "5 hours").await?;
    call(&db, Some(session), "session_judge", "4 hours 30 minutes").await?;
    call(&db, Some(session), "reply_label", "1 hour").await?;
    call(&db, Some(session), "supply_verdict", "1 hour").await?;

    let findings = db.findings("judged_after_end").await?;
    assert!(
        !findings.iter().any(|f| mentions(f, session)),
        "{findings:?}"
    );
    db.cleanup().await
}

#[tokio::test]
async fn calls_without_session_finds_actor_call() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    call(&db, None, "correction_classifier", "1 hour").await?;

    let findings = db.findings("calls_without_session").await?;
    let Some(found) = findings
        .iter()
        .find(|f| f.resource == "correction_classifier")
    else {
        anyhow::bail!(
            "no finding for correction_classifier: {:?}",
            resources(&findings)
        );
    };
    assert!(found.evidence["calls"].as_i64().unwrap_or(0) >= 1);
    db.cleanup().await
}

#[tokio::test]
async fn calls_without_session_ignores_unlisted_actors_and_calls_with_a_session()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = db.session(Uuid::new_v4(), "1 minute").await?;
    let unlisted = unique("wsc_actor");
    call(&db, None, &unlisted, "1 hour").await?;
    call(&db, Some(session), "prod_detect", "1 hour").await?;

    let findings = db.findings("calls_without_session").await?;
    let found = resources(&findings);
    assert!(!found.contains(&unlisted), "{found:?}");
    assert!(!found.contains(&"prod_detect".to_owned()), "{found:?}");
    db.cleanup().await
}

#[tokio::test]
async fn calls_without_session_params_list_the_session_actors() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let params: serde_json::Value =
        sqlx::query_scalar("SELECT params FROM wright.checks WHERE name = 'calls_without_session'")
            .fetch_one(db.handle.pool())
            .await?;
    let actors: Vec<String> = serde_json::from_value(params["actors"].clone())?;
    let expected: Vec<String> = SESSION_ACTORS
        .iter()
        .map(|actor| (*actor).to_owned())
        .collect();
    assert_eq!(actors, expected);
    db.cleanup().await
}
