use std::sync::Arc;

use uuid::Uuid;

use super::*;
use crate::feature_toggles::FeatureToggles;
use crate::store::persistence::test_support::{TestDb, seed_machine};

#[tokio::test]
async fn freeze_insert_keeps_first_row() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(&persist.pool, Uuid::new_v4()).await?;
    let session = Uuid::new_v4();
    let at = |version: i64, reminders: bool| SettingsInForce {
        toggles: Arc::new(FeatureToggles {
            reminders,
            ..FeatureToggles::default()
        }),
        version: Some(version),
        ..SettingsInForce::default()
    };
    let first = freeze_row(session, machine, &at(5, true));
    let second = freeze_row(session, machine, &at(6, false));
    let (Some(first), Some(second)) = (first, second) else {
        anyhow::bail!("freeze rows build from any snapshot");
    };
    assert!(persist.insert_toggle_freeze(&first).await?);
    assert!(!persist.insert_toggle_freeze(&second).await?);
    let Some(stored) = persist.load_toggle_freeze(session).await? else {
        anyhow::bail!("the first freeze is stored");
    };
    let Some(resolved) = resolved_of_row(&stored) else {
        anyhow::bail!("the stored freeze reads back");
    };
    assert_eq!(resolved.version, Some(5));
    assert!(resolved.reminders);
    Ok(())
}
