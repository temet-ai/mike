use std::path::PathBuf;

use serde_json::Value;

use super::*;

const FIXED_TIME: &str = "2026-12-08T00:00:00Z";
const FIXED_ID: &str = "00000000-0000-0000-0000-000000000000";
const FIXED_TEXT: [&str; 6] = [
    "instance_id",
    "sha",
    "sha_short",
    "built_at",
    "url",
    "started_at",
];
const FIXED_NUMBER: [&str; 2] = ["uptime_seconds", "knowledge_age_secs"];

fn fixture_path() -> PathBuf {
    crate::store::persistence::test_support::crate_dir().join("tests/fixtures/health_response.json")
}

fn normalise(key: Option<&str>, value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (child, inner) in map.iter_mut() {
                normalise(Some(child.as_str()), inner);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| normalise(key, item)),
        Value::String(text) => {
            if key == Some("boot_generation") {
                *text = FIXED_ID.to_owned();
            } else if key.is_some_and(|key| FIXED_TEXT.contains(&key)) {
                *text = "fixed".to_owned();
            } else if chrono::DateTime::parse_from_rfc3339(text).is_ok() {
                *text = FIXED_TIME.to_owned();
            }
        }
        Value::Number(_) if key.is_some_and(|key| FIXED_NUMBER.contains(&key)) => {
            *value = Value::from(0);
        }
        Value::Bool(_) if key == Some("dirty") || key == Some("key_configured") => {
            *value = Value::Bool(false);
        }
        _ => {}
    }
}

#[tokio::test]
async fn health_response_fixture_is_current() -> anyhow::Result<()> {
    crate::mike_state::local::clear_for_tests();
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    state.in_force.set_version_for_tests(7);
    let Json(response) = health(State(state)).await;
    let mut answer = serde_json::to_value(&response)?;
    normalise(None, &mut answer);
    let rendered = format!("{}\n", serde_json::to_string_pretty(&answer)?);
    let path = fixture_path();
    if std::env::var_os("MIKE_UPDATE_FIXTURES").is_some() {
        std::fs::write(&path, &rendered)?;
    }
    let committed = std::fs::read_to_string(&path)?;
    assert_eq!(
        rendered,
        committed,
        "the health answer changed shape; update {} with MIKE_UPDATE_FIXTURES=1 and copy it to tether's mike_health.json",
        path.display()
    );
    assert_eq!(answer["state"]["settings"]["version"], Value::from(7));
    assert!(answer["instance"]["boot_generation"].is_string());
    Ok(())
}
