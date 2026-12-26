use axum::http::StatusCode;
use sqlx::postgres::PgPoolOptions;

use super::{drawn, opened, stands};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::pool_classes::PoolClasses;

#[tokio::test]
async fn nothing_is_drawn_shown_or_stored_on_the_fallback_database() -> anyhow::Result<()> {
    let unreachable = PgPoolOptions::new().connect_lazy("postgres://127.0.0.1:1/fallback")?;
    unreachable.close().await;
    let fallback =
        PersistHandle::from_pools(PoolClasses::single(unreachable)).into_local_fallback();
    let some = uuid::Uuid::new_v4();
    for refused in [
        drawn(&fallback, "weasel_after", some).await.err(),
        opened(&fallback, some).await.err(),
        stands(&fallback, some).await.err(),
    ] {
        let (status, body) = refused.unwrap_or_default();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        let why = body.0["error"].as_str().unwrap_or_default().to_owned();
        assert!(why.contains("local fallback database"), "{why}");
        assert!(why.contains("nothing was stored"), "{why}");
    }
    Ok(())
}
