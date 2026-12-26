use std::time::Duration;

use reqwest::redirect::Policy;
use thiserror::Error;

use super::prompt::Texts;
use super::settings::LocalAnswerSettings;
use super::{prompt, reply};
use crate::analysis::embeddings::egress::{ALLOW_REMOTE_SETTING, is_loopback_url};
use crate::llm::decisions::local_answers::LocalAnswer;
use crate::llm::decisions::ours::routes::Corrections;
use crate::mike_state::InForce;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Error)]
pub enum Unavailable {
    #[error("the local model could not be reached: {0}")]
    Unreachable(#[from] reqwest::Error),
    #[error("the local model's server answered {0}")]
    ServerError(reqwest::StatusCode),
    #[error("the local model's server runs {runs}, and local_answers.model is set to {set}")]
    AnotherModel { runs: String, set: String },
}

impl Unavailable {
    pub fn may_be_the_turn(&self) -> bool {
        match self {
            Self::Unreachable(error) => error.is_timeout() && !error.is_connect(),
            Self::ServerError(_) => true,
            Self::AnotherModel { .. } => false,
        }
    }
}

pub fn may_leave_the_machine(in_force: &InForce) -> bool {
    in_force
        .load()
        .rows
        .get(ALLOW_REMOTE_SETTING)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

pub fn refused_address(url: &str, may_leave: bool) -> Option<String> {
    (!may_leave && !is_loopback_url(url)).then(|| {
        format!(
            "local_answers.url is on another machine ({}) and {ALLOW_REMOTE_SETTING} is off",
            crate::config::load::redact_url(url)
        )
    })
}

pub fn client() -> Result<reqwest::Client, reqwest::Error> {
    crate::http_client::builder("local-answers")
        .timeout(REQUEST_TIMEOUT)
        .redirect(Policy::none())
        .no_proxy()
        .build()
}

pub async fn ask(
    http: &reqwest::Client,
    settings: &LocalAnswerSettings,
    turn: Texts<'_>,
) -> Result<LocalAnswer, Unavailable> {
    let url = format!(
        "{}/v1/chat/completions",
        settings.url.trim().trim_end_matches('/')
    );
    let response = http
        .post(url)
        .json(&prompt::request(turn, &settings.model))
        .send()
        .await?;
    let status = response.status();
    if status.is_server_error() {
        return Err(Unavailable::ServerError(status));
    }
    let body = response.text().await?;
    if !status.is_success() {
        return Ok(LocalAnswer::Unusable {
            error: format!("HTTP {}: {body}", status.as_u16()),
        });
    }
    match reply::model(&body) {
        Some(runs) if runs != settings.model => Err(Unavailable::AnotherModel {
            runs,
            set: settings.model.clone(),
        }),
        _ => Ok(reply::answer(
            &body,
            &Corrections::of_setting(&settings.corrections, &settings.model),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_on_another_machine_needs_the_remote_setting() {
        for here in [
            "http://127.0.0.1:11437",
            "http://[::1]:11437/",
            "http://localhost:11437",
        ] {
            assert_eq!(refused_address(here, false), None, "{here}");
        }
        for elsewhere in [
            "http://192.168.1.20:11437",
            "https://models.example/v1",
            "http://127.0.0.1@models.example",
            "http://0.0.0.0:11437",
            "127.0.0.1:11437",
        ] {
            assert!(refused_address(elsewhere, false).is_some(), "{elsewhere}");
            assert_eq!(refused_address(elsewhere, true), None, "{elsewhere}");
        }
    }
}
