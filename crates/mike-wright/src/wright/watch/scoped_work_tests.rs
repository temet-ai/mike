use super::fixtures_tests::Db;
use super::scoped_work_test_support::delivery_due_an_hour_ago;

#[tokio::test]
async fn scoped_work_stuck_finds_old_ready_work_and_ignores_an_actor_that_is_off()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let pool = db.handle.pool();
    let (machine, boot) = delivery_due_an_hour_ago(pool).await?;
    let stuck = async || -> anyhow::Result<Option<serde_json::Value>> {
        let findings = db.findings("scoped_work_stuck").await?;
        Ok(findings
            .into_iter()
            .find(|finding| finding.resource == "steering_delivery")
            .map(|finding| finding.evidence))
    };
    let evidence = stuck()
        .await?
        .ok_or_else(|| anyhow::anyhow!("old ready work was not reported"))?;
    assert_eq!(evidence["problems"], serde_json::json!(["ready_not_taken"]));
    assert_eq!(evidence["ready"], 1);

    sqlx::query(
        "INSERT INTO state.workers
                (machine_uuid, worker, boot_id, cadence_kind, record_interval_secs, last_skip)
         VALUES ($1, 'session_job:steering_delivery', $2, 'event', 60, 'toggle_off')",
    )
    .bind(machine)
    .bind(boot)
    .execute(pool)
    .await?;
    assert_eq!(stuck().await?, None);
    db.cleanup().await
}
