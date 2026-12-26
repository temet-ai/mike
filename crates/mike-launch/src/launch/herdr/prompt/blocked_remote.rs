use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::blocked_shown::{Dialog, Shown};

pub const ROUTE: &str = "/api/decisions/blocked-dialog";
pub const SHOWN_ROUTE: &str = "/api/decisions/blocked-dialog/shown";
const TIMEOUT: Duration = Duration::from_secs(4);
#[cfg(not(test))]
const DEFAULT_URL: &str = "http://127.0.0.1:9989";
#[cfg(test)]
const DEFAULT_URL: &str = "http://127.0.0.1:1";
const URL_VAR: &str = "MIKE_INSPECT_URL";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockedDialogRequest {
    pub screen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockedDialogAnswer {
    pub dialog: Option<String>,
    pub layer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<Uuid>,
}

pub fn base_url() -> String {
    match std::env::var(URL_VAR) {
        Ok(url) if !url.trim().is_empty() => url.trim().trim_end_matches('/').to_owned(),
        _ => DEFAULT_URL.to_owned(),
    }
}

pub fn url_of(address: &str) -> String {
    let address = address.trim_end_matches('/');
    if address.contains("://") {
        address.to_owned()
    } else {
        format!("http://{address}")
    }
}

pub fn dialog_named_by(answer: &BlockedDialogAnswer) -> Option<String> {
    if answer.layer != "on" {
        return None;
    }
    answer
        .dialog
        .as_deref()
        .and_then(super::blocked_jev::name_of)
        .map(str::to_owned)
}

async fn post<T: Serialize + Sync>(url: &str, body: &T) -> Result<reqwest::Response, String> {
    let client = mike_base::http_client::direct_builder("blocked-remote")
        .timeout(TIMEOUT)
        .build()
        .map_err(|e| format!("could not build an HTTP client: {e}"))?;
    let response = client
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|e| format!("the proxy at {url} did not answer: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("the proxy at {url} answered {status}"));
    }
    Ok(response)
}

async fn fetch(base: &str, screen: &str) -> Result<BlockedDialogAnswer, String> {
    let body = BlockedDialogRequest {
        screen: super::blocked_signatures::without_secrets(screen),
        session: None,
    };
    post(&format!("{base}{ROUTE}"), &body)
        .await?
        .json()
        .await
        .map_err(|e| format!("the proxy at {base} sent an unreadable answer: {e}"))
}

pub async fn report(base: &str, shown: &Shown) -> Result<(), String> {
    post(&format!("{base}{SHOWN_ROUTE}"), shown).await.map(drop)
}

pub async fn ask(base: &str, screen: &str) -> Option<Dialog> {
    match fetch(base, screen).await {
        Ok(answer) => dialog_named_by(&answer)
            .map(|name| Dialog::answered_by_serve(&name, answer.attempt_id, base)),
        Err(why) => {
            tracing::debug!(%why, "blocked dialog: serve did not name the dialog");
            None
        }
    }
}

#[cfg(test)]
#[path = "blocked_remote_tests.rs"]
mod tests;
