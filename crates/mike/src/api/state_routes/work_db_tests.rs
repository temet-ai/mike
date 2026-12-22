use reqwest::StatusCode;
use serde_json::Value;

use super::db_tests::{get, serve};
use crate::wright::watch::scoped_work_test_support::delivery_due_an_hour_ago;

fn delivery(rows: &Value) -> Value {
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["actor"] == "steering_delivery"))
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn scoped_work_reads_the_same_in_every_state_route() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let pool = served.persist.pool();
    delivery_due_an_hour_ago(pool).await?;
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, actor, request_body, created_at)
         SELECT 'steerer', 'test/model', 'ok', 'steering_delivery', '{\"ask\": 1}',
                now() - interval '1 minute'
           FROM generate_series(1, 5)",
    )
    .execute(pool)
    .await?;
    crate::mike_state::work::read_once(&served.persist).await;

    let (status, state) = get(&served.base, "/api/mike/state").await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["work_known"], true);
    assert!(state["work_read_at"].is_string());
    let in_state = delivery(&state["work"]);
    assert_eq!(in_state["ready"], 1);
    assert_eq!(in_state["calls"], 5);
    assert_eq!(in_state["repeated_calls"], 2);
    assert_eq!(in_state["problems"], serde_json::json!(["ready_not_taken"]));
    assert!(in_state["oldest_ready_secs"].as_f64() > Some(3_590.0));
    let notices = state["notices"].to_string();
    assert!(notices.contains("steering_delivery: 1 ready and not taken"));

    let (status, rows) = get(&served.base, "/api/capabilities").await?;
    assert_eq!(status, StatusCode::OK);
    let row = rows["capabilities"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == "scoped_work"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(row["state"], "degraded");
    assert_eq!(delivery(&row["work"]), in_state);

    let (status, measures) = get(&served.base, "/api/state/measures").await?;
    assert_eq!(status, StatusCode::OK);
    let asked = delivery(&measures["actors"]);
    assert_eq!(
        (&asked["calls"], &asked["repeated_calls"]),
        (&5.into(), &2.into())
    );
    let now = delivery(&measures["work"]);
    for figure in ["ready", "calls", "repeated_calls", "p95_secs", "problems"] {
        assert_eq!(now[figure], in_state[figure], "{figure}");
    }
    let past = "/api/state/measures?to=2026-12-01T00:00:00Z";
    let (status, measures) = get(&served.base, past).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(measures.get("work").is_none());
    served.server.abort();
    served.db.cleanup().await
}
