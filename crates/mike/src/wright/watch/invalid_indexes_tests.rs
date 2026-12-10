use super::fixtures_tests::Db;

const CHECK: &str = "invalid_indexes";

async fn table_with_duplicates(db: &Db) -> anyhow::Result<()> {
    sqlx::query("CREATE TABLE public.wright_invalid_index_probe (v int)")
        .execute(db.handle.pool())
        .await?;
    sqlx::query("INSERT INTO public.wright_invalid_index_probe VALUES (1), (1)")
        .execute(db.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn invalid_indexes_failed_concurrent_build_reports_the_index() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    table_with_duplicates(&db).await?;
    let build = sqlx::query(
        "CREATE UNIQUE INDEX CONCURRENTLY wright_invalid_index_probe_v ON public.wright_invalid_index_probe (v)",
    )
    .execute(db.handle.pool())
    .await;
    assert!(build.is_err());

    let findings = db.findings(CHECK).await?;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].resource, "invalid index: wright_invalid_index_probe_v");
    assert_eq!(
        findings[0].evidence["remedy"],
        "REINDEX INDEX CONCURRENTLY wright_invalid_index_probe_v"
    );
    db.cleanup().await
}

#[tokio::test]
async fn invalid_indexes_valid_indexes_report_nothing() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    table_with_duplicates(&db).await?;
    sqlx::query("CREATE INDEX CONCURRENTLY wright_invalid_index_probe_v ON public.wright_invalid_index_probe (v)")
        .execute(db.handle.pool())
        .await?;
    assert!(db.findings(CHECK).await?.is_empty());
    db.cleanup().await
}
