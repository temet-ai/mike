use crate::db_helpers;
use crate::seed::seed_host_location_at;

use super::support::register;
use serde_json::{Value, json};

#[tokio::test]
async fn roster_resolves_unique_project_path_suffix() -> anyhow::Result<()> {
    let Some(handle) = db_helpers::start_proxy_with_shared_db("http://127.0.0.1:1").await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset — skipping workspace_registration test");
        return Ok(());
    };

    let client = reqwest::Client::new();
    let unique = uuid::Uuid::new_v4();
    let repo_name = format!("temet-proxy-{unique}");
    let absolute_cwd = format!("/Users/tester-{unique}/projects/temet/{repo_name}");
    let canonical_project_path = absolute_cwd.clone();
    seed_host_location_at(&handle.pool, &absolute_cwd).await?;

    let session = uuid::Uuid::new_v4();
    let (status, body) =
        register(&client, &handle.inspect_url, session, &absolute_cwd, None).await?;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let registered_project_id = body["project_id"]
        .as_i64()
        .ok_or_else(|| anyhow::anyhow!("register response missing project_id: {body}"))?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET launcher = 'temet_work', launcher_rule = 'header',
                launched_for = jsonb_build_object('issue', 'temet-ai/mike#629')
          WHERE session_uuid = $1",
    )
    .bind(session)
    .execute(&handle.pool)
    .await?;

    let resp = client
        .get(format!(
            "{}/api/workspace/projects/{repo_name}/roster",
            handle.inspect_url
        ))
        .send()
        .await?;
    let status = resp.status();
    let body: Value = resp.json().await?;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["project_id"], json!(registered_project_id), "{body}");
    assert_eq!(
        body["project_path"],
        json!(canonical_project_path),
        "response must echo the real stored path, not the suffix the caller sent: {body}"
    );
    let roster = body["roster"].as_array().cloned().unwrap_or_default();
    let Some(row) = roster
        .iter()
        .find(|r| r["session_id"] == json!(session.to_string()))
    else {
        anyhow::bail!("session missing from the suffix-resolved roster: {body}");
    };
    assert_eq!(row["launcher"], "temet_work", "{row}");
    assert_eq!(row["launched_for"]["issue"], "temet-ai/mike#629", "{row}");

    handle.shutdown.cancel();
    handle.test_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn roster_ambiguous_project_path_suffix_returns_409_with_candidates() -> anyhow::Result<()> {
    let Some(handle) = db_helpers::start_proxy_with_shared_db("http://127.0.0.1:1").await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset — skipping workspace_registration test");
        return Ok(());
    };

    let client = reqwest::Client::new();
    let unique = uuid::Uuid::new_v4();
    let repo_name = format!("temet-proxy-{unique}");
    let cwd_a = format!("/Users/tester-{unique}/projects/org-a/{repo_name}");
    let cwd_b = format!("/Users/tester-{unique}/projects/org-b/{repo_name}");
    seed_host_location_at(&handle.pool, &cwd_a).await?;
    seed_host_location_at(&handle.pool, &cwd_b).await?;

    let (status_a, body_a) = register(
        &client,
        &handle.inspect_url,
        uuid::Uuid::new_v4(),
        &cwd_a,
        None,
    )
    .await?;
    assert_eq!(status_a, reqwest::StatusCode::OK, "{body_a}");
    let (status_b, body_b) = register(
        &client,
        &handle.inspect_url,
        uuid::Uuid::new_v4(),
        &cwd_b,
        None,
    )
    .await?;
    assert_eq!(status_b, reqwest::StatusCode::OK, "{body_b}");

    let resp = client
        .get(format!(
            "{}/api/workspace/projects/{repo_name}/roster",
            handle.inspect_url
        ))
        .send()
        .await?;
    let status = resp.status();
    let body: Value = resp.json().await?;
    assert_eq!(status, reqwest::StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "ambiguous_project", "{body}");
    let message = body["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(&cwd_a) && message.contains(&cwd_b),
        "ambiguous response must list every candidate project: {message}"
    );

    handle.shutdown.cancel();
    handle.test_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn roster_unknown_project_returns_404_naming_near_projects() -> anyhow::Result<()> {
    let Some(handle) = db_helpers::start_proxy_with_shared_db("http://127.0.0.1:1").await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset — skipping workspace_registration test");
        return Ok(());
    };

    let client = reqwest::Client::new();
    let unique = uuid::Uuid::new_v4();
    let known_cwd = format!("/Users/tester-{unique}/projects/temet/known-project-{unique}");
    seed_host_location_at(&handle.pool, &known_cwd).await?;
    let partial = format!("known-project-{}", &unique.to_string()[..8]);
    let (status, body) = register(
        &client,
        &handle.inspect_url,
        uuid::Uuid::new_v4(),
        &known_cwd,
        None,
    )
    .await?;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    let resp = client
        .get(format!(
            "{}/api/workspace/projects/{partial}/roster",
            handle.inspect_url
        ))
        .send()
        .await?;
    let status = resp.status();
    let body: Value = resp.json().await?;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "project_not_found", "{body}");
    let message = body["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(&known_cwd),
        "the 404 must name the near project: {message}"
    );

    handle.shutdown.cancel();
    handle.test_db.cleanup().await?;
    Ok(())
}
