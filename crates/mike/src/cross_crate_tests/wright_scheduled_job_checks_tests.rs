use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::store::persistence::wright_repo::WrightPersist as _;

#[tokio::test]
async fn scheduled_job_failures_leased_jobs_param_matches_the_scheduler() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let Some(row) = handle
        .wright()
        .wright_check("scheduled_job_failures")
        .await?
    else {
        anyhow::bail!("the seed must hold scheduled_job_failures");
    };
    let mut stored: Vec<String> = serde_json::from_value(row.params["leased_jobs"].clone())?;
    stored.sort_unstable();
    assert_eq!(stored, crate::scheduled_jobs::leased_job_names());
    db.cleanup().await
}
