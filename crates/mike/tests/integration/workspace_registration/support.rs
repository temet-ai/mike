use serde_json::{Value, json};

pub(super) async fn register(
    client: &reqwest::Client,
    inspect_url: &str,
    session_id: uuid::Uuid,
    cwd: &str,
    intent: Option<(&str, &str)>,
) -> anyhow::Result<(reqwest::StatusCode, Value)> {
    let mut body = json!({
        "session_id": session_id.to_string(),
        "cwd": cwd,
        "repo_root": cwd,
    });
    if let Some((goal, next_steps)) = intent {
        body["intent"] = json!(goal);
        body["next_steps"] = json!(next_steps);
    }
    let resp = client
        .post(format!("{inspect_url}/api/workspace/register"))
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let json: Value = resp.json().await?;
    Ok((status, json))
}
