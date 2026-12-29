use std::collections::BTreeMap;

use uuid::Uuid;

use crate::machine_state::{Capability, CapabilityRow};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, seed_machine};

const LINKS: [&str; 3] = ["claude_account", "claude_cli", "provider:claude"];

async fn conditions(
    persist: &PersistHandle,
    machine: Uuid,
) -> anyhow::Result<BTreeMap<String, String>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT link, condition FROM state.machine_links WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_all(persist.pool())
            .await?;
    Ok(rows.into_iter().collect())
}

#[tokio::test]
async fn the_claude_links_read_the_refused_account_and_a_signed_out_cli_first() -> anyhow::Result<()>
{
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let base = db.persist().await?;
    let machine = seed_machine(base.pool(), Uuid::new_v4()).await?;
    let persist = base.as_machine(machine);
    for (cli, account, expected) in [
        (true, false, "account_refused"),
        (false, false, "logged_out"),
        (true, true, "unknown"),
    ] {
        persist
            .record_capabilities(&[
                CapabilityRow::new(Capability::ClaudeCli, cli, None),
                CapabilityRow::new(Capability::ClaudeAccount, account, None),
            ])
            .await?;
        let read = conditions(&persist, machine).await?;
        let wanted: BTreeMap<String, String> = LINKS
            .iter()
            .map(|link| ((*link).to_owned(), expected.to_owned()))
            .collect();
        assert_eq!(read, wanted);
    }
    persist.pool().close().await;
    db.cleanup().await
}
