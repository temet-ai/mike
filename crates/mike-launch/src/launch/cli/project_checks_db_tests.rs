use uuid::Uuid;

use super::{ChecksArgs, apply, render_checks};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::{CheckCommand, CheckKind, CheckSetter};
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

async fn db() -> anyhow::Result<(TestDbHandle, PersistHandle)> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    Ok((db, handle))
}

fn operator(command: &str) -> Option<CheckCommand> {
    Some(CheckCommand {
        command: command.to_owned(),
        set_by: CheckSetter::Operator,
    })
}

#[tokio::test]
async fn project_checks_sets_operator_commands_and_clears_one() -> anyhow::Result<()> {
    let (_db, handle) = db().await?;
    let key = format!("/srv/checks-{}", Uuid::new_v4().simple());
    let project = seed_project(handle.pool(), &key).await?;
    handle
        .set_project_check(project, CheckKind::Lint, "old lint", CheckSetter::Fleet)
        .await?;
    let set = ChecksArgs {
        project: key.clone(),
        test: Some("scripts/cx nextest run".to_owned()),
        build: Some("scripts/cx check --lib {packages}".to_owned()),
        ..ChecksArgs::default()
    };
    apply(&handle, &set).await?;

    let cleared = apply(
        &handle,
        &ChecksArgs {
            project: key,
            clear: vec![CheckKind::Lint],
            ..ChecksArgs::default()
        },
    )
    .await?;

    assert_eq!(cleared.checks.test, operator("scripts/cx nextest run"));
    assert_eq!(
        cleared.checks.build,
        operator("scripts/cx check --lib {packages}")
    );
    assert_eq!(cleared.checks.lint, None);
    let shown = render_checks(&cleared);
    assert!(shown.contains("test   scripts/cx nextest run  (set by operator)"));
    assert!(shown.contains("lint   none"));
    Ok(())
}

#[tokio::test]
async fn project_checks_for_an_unknown_project_is_refused() -> anyhow::Result<()> {
    let (_db, handle) = db().await?;

    let refused = apply(
        &handle,
        &ChecksArgs {
            project: format!("no-such-project-{}", Uuid::new_v4().simple()),
            test: Some("make test".to_owned()),
            ..ChecksArgs::default()
        },
    )
    .await;

    assert!(refused.is_err());
    Ok(())
}
