use uuid::Uuid;

use super::fixture::Fixture;

#[tokio::test]
async fn session_is_automatic_reads_resolution_only() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let location = Some(Uuid::new_v4());
    let cases = [
        ("operator", location, false),
        ("operator", None, false),
        ("location", location, true),
        ("unresolved", None, true),
        ("git", None, true),
    ];
    for (resolution, place, expected) in cases {
        let automatic: bool = sqlx::query_scalar("SELECT projects.session_is_automatic($1, $2)")
            .bind(resolution)
            .bind(place)
            .fetch_one(fx.handle.pool())
            .await?;
        assert_eq!(automatic, expected, "{resolution} with {place:?}");
    }
    Ok(())
}
