use axum::body::Body;
use axum::extract::Request;
use serde_json::json;

use super::*;
use crate::api::lesson_delivery::{
    post_for_prompt,
    supply_calls_tests::{route_on, snapshot},
};
use crate::store::persistence::supplied_items::tests::Fixture;

fn receipt(request_id: Uuid, session: Uuid) -> Receipt {
    Receipt {
        request_id,
        session,
        client: "tether".into(),
        machine: "host-1.local".into(),
        elapsed_ms: 400,
        prompt_ms: 600,
        outcome: "ok".into(),
        offered: 0,
    }
}

#[test]
fn client_report_invalid_time_or_late_offer_is_rejected() {
    let mut r = receipt(Uuid::new_v4(), Uuid::new_v4());
    assert!(r.valid());
    r.elapsed_ms = -1;
    assert!(!r.valid());
    r.elapsed_ms = 601;
    assert!(!r.valid());
    r.prompt_ms = PROMPT_WAITS_MS;
    r.offered = 1;
    assert!(r.valid());
    r.prompt_ms = PROMPT_WAITS_MS + 1;
    assert!(!r.valid());
    r.elapsed_ms = 400;
    r.prompt_ms = 600;
    r.outcome = "timeout".into();
    assert!(!r.valid());
    r.offered = 0;
    assert!(r.valid());
    r.machine = "host\n".into();
    assert!(!r.valid());
}

#[tokio::test]
async fn prompt_receipt_and_server_join_once_even_when_client_writes_first() -> anyhow::Result<()> {
    let fixture = Fixture::shared().await?;
    let state = route_on(&fixture, snapshot(&fixture.lessons, None)).await?;
    let session = fixture.session;
    let id = Uuid::new_v4();
    let report = |r| post_timing(State(state.clone()), Json(r));
    assert_eq!(report(receipt(id, session)).await, StatusCode::NO_CONTENT);
    let request = Request::post("/api/lessons/for-prompt")
        .header("x-request-id", id.to_string())
        .header("x-mike-client", "tether")
        .header("content-type", "application/json")
        .body(Body::from(json!({
            "session":session, "project":"/tmp","prompt":"rotate the kubernetes certificates","card":false
        }).to_string()))?;
    let answer = post_for_prompt(State(state.clone()), request).await;
    assert_eq!(answer.headers()["x-mike-outcome"], "ok");
    let cancelled = Uuid::new_v4();
    {
        let stalled = futures::stream::pending::<Result<axum::body::Bytes, std::io::Error>>();
        let request = Request::post("/api/lessons/for-prompt")
            .header("x-request-id", cancelled.to_string())
            .header("x-mike-client", "tether")
            .header("content-type", "application/json")
            .body(Body::from_stream(stalled))?;
        let mut work = std::pin::pin!(post_for_prompt(State(state.clone()), request));
        assert!(futures::poll!(&mut work).is_pending());
    }
    state.tracker.close();
    state.tracker.wait().await;
    let mut missed = receipt(cancelled, session);
    missed.outcome = "cancelled".to_owned();
    assert_eq!(report(missed).await, StatusCode::NO_CONTENT);
    let saved: bool = sqlx::query_scalar(
        "SELECT NOT answered_in_time AND NOT prompt_in_time AND selected = 0
           AND server_outcome = 'cancelled' AND client_outcome = 'cancelled'
           AND last_phase = 'decode' AND session_uuid = $2
         FROM decisions.lesson_prompt_latency WHERE request_id = $1",
    )
    .bind(cancelled)
    .bind(session)
    .fetch_one(fixture.handle.pool())
    .await?;
    assert!(saved);
    let mut duplicate = receipt(id, session);
    duplicate.outcome = "late".to_owned();
    assert_eq!(report(duplicate).await, StatusCode::NO_CONTENT);
    let result: (bool, bool, String, i32, String, i64, i64) = sqlx::query_as(
        "SELECT answered_in_time,prompt_in_time,machine,selected,reason,server_us,
                sum(phase.value::bigint)::bigint
         FROM decisions.lesson_prompt_latency CROSS JOIN LATERAL jsonb_each_text(phases_us) AS phase
         WHERE request_id = $1 GROUP BY 1,2,3,4,5,6",
    )
    .bind(id)
    .fetch_one(fixture.handle.pool())
    .await?;
    assert!(result.0 && result.1);
    assert_eq!(result.2, "host-1.local");
    assert_eq!(result.3, 0);
    assert_eq!(result.4, "below_floor");
    assert_eq!(result.5, result.6);
    fixture._db.cleanup().await
}
