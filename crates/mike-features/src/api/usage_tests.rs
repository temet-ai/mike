use super::*;

#[test]
fn unconfigured_response_serializes_to_bare_configured_false() -> anyhow::Result<()> {
    let value = serde_json::to_value(OpenRouterUsageResponse::unconfigured())?;
    assert_eq!(value, serde_json::json!({"configured": false}));
    Ok(())
}

#[tokio::test]
async fn fetch_from_openrouter_degrades_gracefully_on_credits_403() -> anyhow::Result<()> {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/key"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {
                    "label": "sk-or-v1-abc...xyz",
                    "usage": 1.5,
                    "is_free_tier": false
                }
            })),
        )
        .mount(&server)
        .await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/credits"))
        .respond_with(
            wiremock::ResponseTemplate::new(403)
                .set_body_string("Only management keys can fetch credits"),
        )
        .mount(&server)
        .await;

    let client = mike_base::http_client::client("usage");
    let response = fetch_from_openrouter(&client, &server.uri(), "sk-test", None).await?;

    assert!(response.configured);
    assert_eq!(response.label.as_deref(), Some("sk-or-v1-abc...xyz"));
    assert!((response.usage_total.unwrap_or_default() - 1.5).abs() < 1e-9);
    assert!(response.credits_unavailable);
    assert!(response.credits_total.is_none());
    assert!(response.credits_used.is_none());
    assert!(response.credits_remaining.is_none());

    let value = serde_json::to_value(&response)?;
    assert_eq!(value["credits_unavailable"], true);
    assert!(value.get("credits_total").is_none());
    assert_eq!(value["top_up_url"], TOP_UP_URL);
    assert!(
        value.get("recorded_month_usd").is_none(),
        "no persist handle given, so the DB-derived fields must be omitted, not fabricated"
    );
    assert!(value.get("avg_daily_spend_7d_usd").is_none());
    assert!(value.get("days_left").is_none());
    Ok(())
}

#[tokio::test]
async fn fetch_from_openrouter_still_fails_on_non_403_credits_error() -> anyhow::Result<()> {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/key"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"label": "sk-or-v1-abc...xyz", "usage": 0.0, "is_free_tier": false}
            })),
        )
        .mount(&server)
        .await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/credits"))
        .respond_with(wiremock::ResponseTemplate::new(503).set_body_string("unavailable"))
        .mount(&server)
        .await;

    let client = mike_base::http_client::client("usage");
    let result = fetch_from_openrouter(&client, &server.uri(), "sk-test", None).await;
    assert!(result.is_err(), "expected an Err for a non-403 failure");
    Ok(())
}

#[test]
fn month_start_utc_truncates_to_first_of_month() -> anyhow::Result<()> {
    let now = "2026-09-28T11:48:14Z".parse::<DateTime<Utc>>()?;
    assert_eq!(
        month_start_utc(now).to_rfc3339(),
        "2026-09-01T00:00:00+00:00"
    );
    Ok(())
}

#[test]
fn day_start_utc_truncates_to_midnight() -> anyhow::Result<()> {
    let now = "2026-09-28T11:48:14Z".parse::<DateTime<Utc>>()?;
    assert_eq!(day_start_utc(now).to_rfc3339(), "2026-09-28T00:00:00+00:00");
    Ok(())
}

#[test]
fn compute_unrecorded_month_floors_at_zero() {
    assert_eq!(compute_unrecorded_month(10.0, 15.0), 0.0);
    assert!((compute_unrecorded_month(15.0, 10.0) - 5.0).abs() < 1e-9);
}

#[test]
fn compute_avg_daily_spend_7d_divides_by_seven() {
    assert!((compute_avg_daily_spend_7d(7.0) - 1.0).abs() < 1e-9);
}

#[test]
fn compute_days_left_none_when_avg_zero_or_negative() {
    assert_eq!(compute_days_left(10.0, 0.0), None);
    assert_eq!(compute_days_left(10.0, -1.0), None);
}

#[test]
fn compute_days_left_some_when_avg_positive() -> anyhow::Result<()> {
    let days = compute_days_left(10.0, 2.0).ok_or_else(|| anyhow::anyhow!("avg is positive"))?;
    assert!((days - 5.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn compute_days_left_negative_balance_yields_negative_days() -> anyhow::Result<()> {
    let balance = 80.0 - 80.19;
    let avg_daily = 36.12 / 30.0;
    let days =
        compute_days_left(balance, avg_daily).ok_or_else(|| anyhow::anyhow!("avg is positive"))?;
    assert!(
        days < 0.0,
        "an already-negative balance must report negative runway, not None"
    );
    Ok(())
}

#[tokio::test]
async fn recorded_month_and_avg_7d_none_without_persist() {
    let (recorded, avg) = recorded_month_and_avg_7d(None).await;
    assert_eq!(recorded, None);
    assert_eq!(avg, None);
}

#[tokio::test]
async fn failed_openrouter_call_to_an_address_with_credentials_shows_none_of_them() {
    let client = reqwest::Client::new();
    let url = "http://ada:se-cret@127.0.0.1:1/credits?key=se-cret";
    let key = fetch_json::<serde_json::Value>(&client, url, "k").await;
    let CreditsOutcome::Failed(credits) = fetch_credits(&client, url, "k").await else {
        panic!("a refused port answered");
    };
    let shown = format!("{key:?} {credits:?}");
    assert_eq!(shown.matches("127.0.0.1:1/credits").count(), 2, "{shown}");
    assert!(!shown.contains("se-cret"), "{shown}");
}
