use mike::config::ProxyConfig;
use mike::state::AppState;
use mike::store::persistence::PersistHandle;
use mike::store::persistence::pool_classes::PoolClasses;
use serde_json::json;
use sqlx::postgres::PgPoolOptions;

use super::{Api, SPA};

#[tokio::test]
async fn no_label_is_written_while_mike_runs_on_its_fallback_database() -> anyhow::Result<()> {
    let unreachable = PgPoolOptions::new().connect_lazy("postgres://127.0.0.1:1/fallback")?;
    unreachable.close().await;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let handle = PersistHandle::from_pools(PoolClasses::single(unreachable));
    state.persist = Some(handle.into_local_fallback());
    let api = Api::on(state).await?;
    let uuid = uuid::Uuid::new_v4();
    let writes = [
        (
            "/api/eval/labels".to_owned(),
            json!({
                "subject": {"kind": "turn", "turn_id": 1},
                "labels": [{"axis": "reaction", "label": "accepted"}],
            }),
        ),
        ("/api/eval/labels/1/withdraw".to_owned(), json!({})),
        ("/api/eval/labels/1/confirm".to_owned(), json!({})),
        (
            "/api/eval/labels/relay".to_owned(),
            json!({
                "subject_kind": "turn", "turn_id": 1, "axis": "reaction", "label": "accepted",
                "operator_quote": "please add a retry", "quote_session_id": uuid,
            }),
        ),
        (
            format!("/api/steering/evaluations/{uuid}/label"),
            json!({"label": "right"}),
        ),
        (
            "/api/improvement/lessons/1/reject".to_owned(),
            json!({"reason": "not_a_correction"}),
        ),
        (
            "/api/decisions/blind-checks".to_owned(),
            json!({"point": "directive", "session_id": uuid}),
        ),
        (
            format!("/api/decisions/blind-checks/{uuid}/open"),
            json!({}),
        ),
    ];
    for (route, body) in writes {
        let (status, refused) = api.post(&route, body, Some(SPA)).await?;
        assert_eq!(status, 503, "{route}: {refused}");
        let why = refused["error"].as_str().unwrap_or_default();
        assert!(why.contains("local fallback database"), "{route}: {why}");
        assert!(why.contains("nothing was stored"), "{route}: {why}");
    }
    let facts = format!("/api/decisions/blind-checks/{uuid}/open");
    let (status, _) = api.post(&facts, json!({}), None).await?;
    assert_eq!(status, 403, "facts are for mike's own page");
    api.stop();
    Ok(())
}
