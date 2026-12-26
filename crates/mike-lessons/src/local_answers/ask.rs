use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use thiserror::Error;

use super::part::LocalAnswerSettings;
use super::{prompt, reply};
use crate::llm::decisions::local_answers::{LocalAnswer, WaitingTurn};
use crate::semantic::egress::is_loopback_url;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Error)]
pub enum Unavailable {
    #[error("the local model could not be reached: {0}")]
    Unreachable(#[from] reqwest::Error),
    #[error("the local model's server answered {0}")]
    ServerError(reqwest::StatusCode),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timed {
    pub answer: LocalAnswer,
    pub latency_ms: i32,
}

pub fn refused_address(url: &str) -> Option<String> {
    (!is_loopback_url(url)).then(|| {
        format!(
            "local_answers.url must be a loopback address, and is {}",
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
    turn: &WaitingTurn,
) -> Result<Timed, Unavailable> {
    let url = format!(
        "{}/v1/chat/completions",
        settings.url.trim().trim_end_matches('/')
    );
    let asked = Instant::now();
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
    let latency_ms = i32::try_from(asked.elapsed().as_millis()).unwrap_or(i32::MAX);
    let answer = if status.is_success() {
        reply::answer(&body)
    } else {
        LocalAnswer::Unusable {
            error: format!("HTTP {}: {body}", status.as_u16()),
        }
    };
    Ok(Timed { answer, latency_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_address_is_any_that_is_not_on_this_machine() {
        for here in [
            "http://127.0.0.1:11437",
            "http://[::1]:11437/",
            "http://localhost:11437",
        ] {
            assert_eq!(refused_address(here), None, "{here}");
        }
        for elsewhere in [
            "http://192.168.1.20:11437",
            "https://models.example/v1",
            "http://127.0.0.1@models.example",
            "http://0.0.0.0:11437",
            "127.0.0.1:11437",
        ] {
            assert!(refused_address(elsewhere).is_some(), "{elsewhere}");
        }
    }
}
