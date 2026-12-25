use super::*;

fn required_admin_url() -> anyhow::Result<Option<String>> {
    let admin_url = super::super::requirements::admin_url()?;
    guard_against_dev_db(&admin_url)?;
    Ok(Some(admin_url))
}

async fn connect_single(url: &str) -> anyhow::Result<PgConnection> {
    Ok(PgConnection::connect(url).await?)
}

fn unique_prefix(case: &str) -> String {
    format!(
        "claude_proxy_test_{case}_{}_",
        uuid::Uuid::new_v4().simple()
    )
}

async fn create_empty_db(admin: &mut PgConnection, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(name.len() <= 63, "the server cuts {name} to 63 characters");
    admin
        .execute(AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
        .await?;
    Ok(())
}

async fn db_exists(admin: &mut PgConnection, name: &str) -> anyhow::Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
            .bind(name)
            .fetch_one(admin)
            .await?,
    )
}

async fn force_drop(admin: &mut PgConnection, name: &str) {
    let _ = admin
        .execute(AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"
        )))
        .await;
}

#[test]
fn guard_rejects_dev_db_by_name() -> anyhow::Result<()> {
    let err = match guard_against_dev_db("postgres://proxy:proxy@localhost:6666/claude_proxy") {
        Ok(()) => anyhow::bail!("guard_against_dev_db must reject the dev DB name"),
        Err(e) => e,
    };
    let msg = err.to_string();
    assert!(msg.contains("dev database"), "got: {msg}");
    assert!(msg.contains("claude_proxy"), "got: {msg}");
    Ok(())
}

#[test]
fn guard_accepts_admin_db() -> anyhow::Result<()> {
    guard_against_dev_db("postgres://proxy:proxy@localhost:6666/postgres")?;
    Ok(())
}

#[test]
fn guard_rejects_the_capture_instance_port_whatever_the_database_name() -> anyhow::Result<()> {
    let err = match guard_against_dev_db("postgres://postgres:postgres@127.0.0.1:5440/postgres") {
        Ok(()) => anyhow::bail!("guard_against_dev_db must reject the capture instance port"),
        Err(e) => e,
    };
    let msg = err.to_string();
    assert!(msg.contains("mike#314"), "got: {msg}");
    assert!(msg.contains("127.0.0.1:5440"), "got: {msg}");
    Ok(())
}

#[test]
fn guard_accepts_the_test_instance_port() -> anyhow::Result<()> {
    guard_against_dev_db("postgres://postgres:postgres@127.0.0.1:6667/postgres")?;
    Ok(())
}

#[tokio::test]
async fn instance_guard_refuses_an_instance_hosting_the_marker_database() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let marker = format!("claude_proxy_test_marker_{}", uuid::Uuid::new_v4().simple());
    create_empty_db(&mut admin, &marker).await?;
    let refused = refuse_instance_hosting(&mut admin, &marker).await;
    force_drop(&mut admin, &marker).await;
    admin.close().await?;
    let err = match refused {
        Ok(()) => anyhow::bail!("an instance hosting the marker database must be refused"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("mike#314"), "got: {err}");
    Ok(())
}

#[tokio::test]
async fn instance_guard_accepts_an_instance_without_the_marker_database() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    refuse_instance_hosting(&mut admin, "claude_proxy_test_no_such_marker").await?;
    guard_against_capture_instance(&mut admin).await?;
    Ok(())
}

#[tokio::test]
async fn sweep_spares_a_database_created_inside_the_minimum_age() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let prefix = unique_prefix("fresh");
    let fresh = format!("{prefix}db");
    create_empty_db(&mut admin, &fresh).await?;
    sweep_orphans(&mut admin, &prefix, "unrelated_keep", 60).await?;
    let survived = db_exists(&mut admin, &fresh).await?;
    force_drop(&mut admin, &fresh).await;
    admin.close().await?;
    assert!(
        survived,
        "a database created seconds ago with no connection must survive a 60 minute sweep"
    );
    Ok(())
}

#[tokio::test]
async fn sweep_spares_a_database_with_a_live_connection_even_when_old_enough() -> anyhow::Result<()>
{
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let prefix = unique_prefix("live");
    let in_use = format!("{prefix}db");
    create_empty_db(&mut admin, &in_use).await?;
    let mut user = connect_single(&replace_db_name(&admin_url, &in_use)?).await?;
    sqlx::query("SELECT 1").execute(&mut user).await?;
    sweep_orphans(&mut admin, &prefix, "unrelated_keep", 0).await?;
    let survived = db_exists(&mut admin, &in_use).await?;
    user.close().await?;
    force_drop(&mut admin, &in_use).await;
    admin.close().await?;
    assert!(survived, "a database with a live connection must survive");
    Ok(())
}

#[tokio::test]
async fn sweep_spares_the_kept_run_database_and_drops_an_old_orphan() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let prefix = unique_prefix("orphan");
    let kept = format!("{prefix}kept");
    let orphan = format!("{prefix}old");
    create_empty_db(&mut admin, &kept).await?;
    create_empty_db(&mut admin, &orphan).await?;
    sweep_orphans(&mut admin, &prefix, &kept, 0).await?;
    let kept_survived = db_exists(&mut admin, &kept).await?;
    let orphan_survived = db_exists(&mut admin, &orphan).await?;
    force_drop(&mut admin, &kept).await;
    force_drop(&mut admin, &orphan).await;
    admin.close().await?;
    assert!(kept_survived, "the kept run database must survive");
    assert!(
        !orphan_survived,
        "an old database with no connection must be dropped"
    );
    Ok(())
}

#[tokio::test]
async fn sweep_leaves_databases_outside_its_prefix_alone() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let other = unique_prefix("other");
    let mine = unique_prefix("mine");
    let bystander = format!("{other}db");
    create_empty_db(&mut admin, &bystander).await?;
    sweep_orphans(&mut admin, &mine, "unrelated_keep", 0).await?;
    let survived = db_exists(&mut admin, &bystander).await?;
    force_drop(&mut admin, &bystander).await;
    admin.close().await?;
    assert!(
        survived,
        "a database outside the sweep prefix must not be touched"
    );
    Ok(())
}

#[tokio::test]
async fn finished_run_sweep_drops_only_runs_without_a_live_process() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let mut live_process = connect_single(&admin_url).await?;
    let prefix = unique_prefix("runs");
    let (mine, live, over) = (
        format!("{prefix}mine"),
        format!("{prefix}live"),
        format!("{prefix}over"),
    );
    for name in [&mine, &live, &over] {
        create_empty_db(&mut admin, name).await?;
    }
    mark_run_alive(&mut live_process, &live).await?;
    let names = RunNames {
        shared: &prefix,
        of_run: "none",
    };

    sweep_finished_runs(&mut admin, names, &mine).await?;
    let after_one = [
        db_exists(&mut admin, &mine).await?,
        db_exists(&mut admin, &live).await?,
        db_exists(&mut admin, &over).await?,
    ];
    live_process.close().await?;
    sqlx::query("SELECT pg_advisory_lock($1, hashtext($2))")
        .bind(RUN_ALIVE_KEY)
        .bind(&live)
        .execute(&mut admin)
        .await?;
    sweep_finished_runs(&mut admin, names, &mine).await?;
    let live_after_its_end = db_exists(&mut admin, &live).await?;
    for name in [&mine, &live, &over] {
        force_drop(&mut admin, name).await;
    }
    admin.close().await?;

    assert_eq!(after_one, [true, true, false], "mine, live, over");
    assert!(!live_after_its_end, "a run that has ended must be dropped");
    Ok(())
}

async fn wait_until_nobody_marks(admin: &mut PgConnection, run: RunKey) -> anyhow::Result<()> {
    sqlx::query("SELECT pg_advisory_lock($1, $2), pg_advisory_unlock($1, $2)")
        .bind(RUN_ALIVE_KEY)
        .bind(run.0)
        .execute(admin)
        .await?;
    Ok(())
}

#[tokio::test]
async fn finished_run_sweep_drops_what_the_tests_of_a_killed_run_left() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let mut live_process = connect_single(&admin_url).await?;
    let mut killed_process = connect_single(&admin_url).await?;
    let mine = mark_run_alive(&mut admin, &run_db_name()).await?;
    let live = mark_run_alive(&mut live_process, &unique_prefix("live")).await?;
    let over = mark_run_alive(&mut killed_process, &unique_prefix("over")).await?;
    let names = [mine, live, over].map(RunKey::database_name);
    for name in &names {
        create_empty_db(&mut admin, name).await?;
        sweep_orphans(&mut admin, name, "unrelated_keep", 0).await?;
        assert!(
            db_exists(&mut admin, name).await?,
            "{name} was swept by age"
        );
    }
    killed_process.close().await?;
    wait_until_nobody_marks(&mut admin, over).await?;

    sweep_finished_runs(&mut admin, RUN_NAMES, &run_db_name()).await?;
    wait_until_nobody_marks(&mut admin, over).await?;
    let mut kept = Vec::new();
    for name in &names {
        kept.push(db_exists(&mut admin, name).await?);
        force_drop(&mut admin, name).await;
    }
    live_process.close().await?;
    admin.close().await?;

    assert_eq!(kept, [true, true, false], "mine, live, over");
    Ok(())
}

#[tokio::test]
async fn isolated_database_is_named_after_its_run() -> anyhow::Result<()> {
    let Some(test_db) = crate::store::persistence::test_support::TestDb::bootstrap().await? else {
        return Ok(());
    };
    let isolated = test_db.acquire_isolated().await?;
    let mut admin = connect_single(&super::super::requirements::admin_url()?).await?;
    let run = mark_run_alive(&mut admin, &run_db_name()).await?;
    admin.close().await?;
    let name = extract_db_name(&isolated.database_url)?;
    isolated.cleanup().await?;
    let expected = format!("{}{:08x}_", RUN_NAMES.of_run, run.0);
    assert!(
        name.starts_with(&expected),
        "{name} is not one of {expected}"
    );
    assert!(name.len() <= 63, "{name}");
    Ok(())
}

#[tokio::test]
async fn bootstrap_marks_its_run_alive_for_as_long_as_the_process_lives() -> anyhow::Result<()> {
    let Some(test_db) = crate::store::persistence::test_support::TestDb::bootstrap().await? else {
        return Ok(());
    };
    drop(test_db);
    let mut other_run = connect_single(&super::super::requirements::admin_url()?).await?;
    let called_finished: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1, hashtext($2))")
        .bind(RUN_ALIVE_KEY)
        .bind(run_db_name())
        .fetch_one(&mut other_run)
        .await?;
    other_run.close().await?;
    assert!(!called_finished);
    Ok(())
}

fn unique_template_prefix(case: &str) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    format!("{TEMPLATE_NAME_PREFIX}{case}_{}_", &id[..12])
}

#[tokio::test]
async fn template_sweep_drops_an_old_unused_template_and_keeps_the_current_one()
-> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let prefix = unique_template_prefix("stale");
    let current = format!("{prefix}current");
    let stale = format!("{prefix}stale");
    create_empty_db(&mut admin, &current).await?;
    create_empty_db(&mut admin, &stale).await?;
    sweep_stale_templates(&mut admin, &prefix, &current, 0).await?;
    let current_survived = db_exists(&mut admin, &current).await?;
    let stale_survived = db_exists(&mut admin, &stale).await?;
    force_drop(&mut admin, &current).await;
    force_drop(&mut admin, &stale).await;
    admin.close().await?;
    assert!(current_survived, "the current template must survive");
    assert!(
        !stale_survived,
        "an old template with no connection must be dropped"
    );
    Ok(())
}

#[tokio::test]
async fn template_sweep_spares_a_template_younger_than_the_minimum_age() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let prefix = unique_template_prefix("young");
    let young = format!("{prefix}db");
    create_empty_db(&mut admin, &young).await?;
    sweep_stale_templates(&mut admin, &prefix, "unrelated_keep", 60).await?;
    let survived = db_exists(&mut admin, &young).await?;
    force_drop(&mut admin, &young).await;
    admin.close().await?;
    assert!(
        survived,
        "a template built seconds ago must survive a 60 minute sweep"
    );
    Ok(())
}

#[tokio::test]
async fn template_sweep_drops_an_old_template_marked_ready() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let prefix = unique_template_prefix("ready");
    let stale = format!("{prefix}stale");
    create_empty_db(&mut admin, &stale).await?;
    mark_template_ready(&mut admin, &stale, uuid::Uuid::new_v4()).await?;
    sweep_stale_templates(&mut admin, &prefix, "unrelated_keep", 0).await?;
    let survived = db_exists(&mut admin, &stale).await?;
    if survived {
        admin
            .execute(AssertSqlSafe(format!(
                "ALTER DATABASE \"{stale}\" IS_TEMPLATE false"
            )))
            .await?;
        force_drop(&mut admin, &stale).await;
    }
    admin.close().await?;
    assert!(
        !survived,
        "an old template marked ready must be unmarked and dropped"
    );
    Ok(())
}

#[tokio::test]
async fn prepare_template_leaves_the_template_marked_ready() -> anyhow::Result<()> {
    let Some(admin_url) = required_admin_url()? else {
        return Ok(());
    };
    let mut admin = connect_single(&admin_url).await?;
    let host = crate::machine_identity::load_default().await?.machine_uuid;
    prepare_template_db(&mut admin, &admin_url, host).await?;
    let ready = ready_template(&mut admin, template_db_name()?)
        .await?
        .is_some();
    admin.close().await?;
    assert!(
        ready,
        "a prepared template is marked ready so later test processes skip connecting to it"
    );
    Ok(())
}

#[tokio::test]
async fn acquire_returns_the_shared_run_database_and_isolated_returns_its_own() -> anyhow::Result<()>
{
    let Some(test_db) = crate::store::persistence::test_support::TestDb::bootstrap().await? else {
        return Ok(());
    };
    let first = test_db.acquire().await?;
    let second = test_db.acquire().await?;
    assert_eq!(first.database_url, second.database_url);
    let isolated = test_db.acquire_isolated().await?;
    assert_ne!(first.database_url, isolated.database_url);
    isolated.cleanup().await?;
    Ok(())
}
