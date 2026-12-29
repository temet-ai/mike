use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use tower::ServiceExt as _;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::scheduled_jobs::report::report_db_tests::save_alarmed_run;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_machine};

async fn body_at(app: &Router, id: i64) -> anyhow::Result<(u16, String, String)> {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .header("host", "127.0.0.1:9989")
                .uri(format!("/api/scheduled-jobs/runs/{id}/report"))
                .body(Body::empty())?,
        )
        .await?;
    let kind = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let status = response.status().as_u16();
    let body = to_bytes(response.into_body(), usize::MAX).await?;
    Ok((status, kind, String::from_utf8(body.to_vec())?))
}

#[tokio::test]
async fn a_runs_report_is_the_one_that_run_wrote() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    let home = tempfile::tempdir()?;
    let first = save_alarmed_run(&persist, machine, home.path(), Some("first run")).await?;
    let second = save_alarmed_run(&persist, machine, home.path(), Some("second run")).await?;
    let without = save_alarmed_run(&persist, machine, home.path(), None).await?;
    let state = AppState::new(ProxyConfig {
        persist_enabled: true,
        database_url: Some(db.database_url.clone()),
        ..ProxyConfig::for_tests_in_memory()
    })
    .await?;
    let app = crate::app::inspect_router(state);
    for (id, body) in [(first, "first run"), (second, "second run")] {
        let (status, kind, text) = body_at(&app, id).await?;
        assert_eq!((status, text.as_str()), (200, body));
        assert_eq!(kind, "text/plain; charset=utf-8");
    }
    assert_eq!(body_at(&app, without).await?.0, 404);
    Ok(())
}
