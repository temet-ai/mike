use uuid::Uuid;

use super::join::join_as;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

async fn isolated() -> anyhow::Result<Option<(TestDbHandle, PersistHandle)>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    Ok(Some((db, persist)))
}

async fn seed(persist: &PersistHandle, host: &str) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    join_as(&persist.clone().as_machine(machine), machine, host, &[]).await?;
    Ok(machine)
}

async fn insert_handed_off(
    persist: &PersistHandle,
    owning_part: &str,
    machine: Option<Uuid>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO wright.followups
                (kind, title, body, owning_part, state, issue_number, fixer_session,
                 fixer_machine_uuid, handed_off_at)
         VALUES ('code_defect', 'handed off followup', 'body', $1, 'handed_off', 671, $2, $3,
                 now())
         RETURNING id",
    )
    .bind(owning_part)
    .bind(Uuid::new_v4())
    .bind(machine)
    .fetch_one(persist.pool())
    .await
}

#[tokio::test]
async fn dropped_copies_columns_and_triggers_absent() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT table_schema || '.' || table_name || '.' || column_name
           FROM information_schema.columns
          WHERE (table_schema, table_name, column_name) IN
                (('memory', 'skill_installs', 'machine_name'),
                 ('wright', 'followups', 'fixer_machine'))",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(columns, Vec::<String>::new());
    let triggers: Vec<String> = sqlx::query_scalar(
        "SELECT tgrelid::regclass::text || ' ' || tgname
           FROM pg_trigger
          WHERE tgrelid IN ('memory.skill_installs'::regclass, 'wright.followups'::regclass)
            AND NOT tgisinternal
          ORDER BY 1",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(
        triggers,
        [
            "memory.skill_installs trg_skill_installs_change_generation",
            "memory.skill_installs trg_skill_installs_change_generation_upd",
            "wright.followups followups_to_inbox",
            "wright.followups trg_wright_followups_row_changed",
            "wright.followups trg_wright_followups_row_changed_update",
        ]
    );
    db.cleanup().await
}

#[tokio::test]
async fn followup_handed_off_without_machine_uuid_refused() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "handoff-host").await?;
    let refused = insert_handed_off(&persist, "crates/without-uuid", None).await;
    let constraint = match refused {
        Err(sqlx::Error::Database(error)) => error.constraint().map(str::to_owned),
        other => anyhow::bail!("expected a check violation, got {other:?}"),
    };
    assert_eq!(
        constraint.as_deref(),
        Some("followups_handed_off_has_fixer")
    );
    insert_handed_off(&persist, "crates/with-uuid", Some(machine)).await?;
    db.cleanup().await
}

#[tokio::test]
async fn followups_check_query_names_fixer_from_machine() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "stuck-fixer-host").await?;
    persist.rename_machine(machine, "Stuck Fixer").await?;
    let followup: i64 = sqlx::query_scalar(
        "INSERT INTO wright.followups (kind, title, body, state, fixer_machine_uuid)
         VALUES ('code_defect', 'stuck followup', 'body', 'stuck', $1)
         RETURNING id",
    )
    .bind(machine)
    .fetch_one(persist.pool())
    .await?;
    let query: String =
        sqlx::query_scalar("SELECT query FROM wright.checks WHERE name = 'wright_followups'")
            .fetch_one(persist.pool())
            .await?;
    let rows: Vec<(String, String, serde_json::Value)> = sqlx::query_as(sqlx::AssertSqlSafe(query))
        .bind(sqlx::types::Json(serde_json::json!({"window_days": 7})))
        .fetch_all(persist.pool())
        .await?;
    let evidence = rows
        .into_iter()
        .find(|(scope, resource, _)| scope == "followup" && *resource == followup.to_string())
        .map(|(_, _, evidence)| evidence)
        .ok_or_else(|| anyhow::anyhow!("the stuck follow-up was not reported"))?;
    assert_eq!(evidence["fixer_machine"], "Stuck Fixer");
    assert_eq!(evidence["fixer_machine_uuid"], machine.to_string());
    db.cleanup().await
}

#[tokio::test]
async fn machine_now_without_heartbeat_down_despite_lease_and_calls() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "no-heartbeat-host").await?;
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', now() - interval '60 seconds', NULL)",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .execute(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.worker_leases (role, machine_uuid, heartbeat_at)
         VALUES ('memory_review', $1, now())",
    )
    .bind(machine)
    .execute(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.calls (created_at, role, model, outcome, machine_uuid)
         VALUES (now(), 'side_call', 'claude/haiku', 'ok', $1)",
    )
    .bind(machine)
    .execute(persist.pool())
    .await?;
    let row: (bool, String, Vec<String>) =
        sqlx::query_as("SELECT up, up_basis, roles FROM state.machine_now WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_one(persist.pool())
            .await?;
    assert_eq!(
        row,
        (false, "down".to_owned(), vec!["memory_review".to_owned()])
    );
    db.cleanup().await
}

#[tokio::test]
async fn machine_now_reads_only_machine_tables() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let relations: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT d.refobjid::regclass::text
           FROM pg_depend d
           JOIN pg_rewrite r ON r.oid = d.objid
          WHERE d.classid = 'pg_rewrite'::regclass
            AND d.refclassid = 'pg_class'::regclass
            AND r.ev_class = 'state.machine_now'::regclass
            AND d.refobjid <> 'state.machine_now'::regclass
          ORDER BY 1",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(
        relations,
        vec![
            "llm.worker_leases".to_owned(),
            "projects.machine_capabilities".to_owned(),
            "projects.machines".to_owned(),
            "state.machine_beat".to_owned(),
            "state.machine_build".to_owned(),
        ]
    );
    db.cleanup().await
}
