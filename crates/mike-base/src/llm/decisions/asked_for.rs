use std::collections::HashMap;
use std::future::Future;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::ours::local::prompt_trace;
use crate::store::models::RequestId;
use crate::store::persistence::{PersistError, PersistHandle};

const OPEN_FOR: Duration = Duration::from_secs(3_600);
const MOST_OPEN: usize = 8_192;
const SHORTEST_WITHIN_A_LONGER_TEXT: usize = 40;
const LONGEST_ID: usize = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AskedFor {
    #[default]
    Nothing,
    Request(RequestId),
    Prompt(Uuid),
    ToolResult(Uuid),
}

impl AskedFor {
    fn code(self) -> &'static str {
        match self {
            Self::Prompt(_) => "prompt",
            Self::ToolResult(_) => "tool_result",
            Self::Nothing | Self::Request(_) => "request",
        }
    }
}

tokio::task_local! {
    static ASKED_FOR: AskedFor;
}

pub fn now() -> AskedFor {
    ASKED_FOR
        .try_with(|asked_for| *asked_for)
        .ok()
        .or_else(|| prompt_trace().map(|(call, _)| AskedFor::Prompt(call)))
        .unwrap_or_default()
}

pub async fn within<F: Future>(asked_for: AskedFor, call: F) -> F::Output {
    ASKED_FOR.scope(asked_for, call).await
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Prompt {
    session: String,
    text: String,
}

#[derive(Debug)]
struct Open {
    prompt: Option<Prompt>,
    tool_use: Option<String>,
    attempts: Vec<Uuid>,
    captured: Option<RequestId>,
    at: Instant,
}

#[derive(Debug, Default)]
struct Ledger(HashMap<AskedFor, Open>);

fn whole_lines(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn stands_in(text: &str, longer: &str) -> bool {
    text.len() >= SHORTEST_WITHIN_A_LONGER_TEXT
        && text != longer
        && format!("\n{longer}\n").contains(&format!("\n{text}\n"))
}

fn result_of(session: &str, tool_use: &str) -> AskedFor {
    let digest = Sha256::digest(format!("{session}\n{tool_use}"));
    let head: Vec<u8> = digest.iter().copied().take(16).collect();
    AskedFor::ToolResult(Uuid::from_slice(&head).unwrap_or_default())
}

fn is_an_id(text: &str) -> bool {
    (1..=LONGEST_ID).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

impl Ledger {
    fn open(&mut self, key: AskedFor, now: Instant) -> &mut Open {
        self.0
            .retain(|_, open| now.saturating_duration_since(open.at) < OPEN_FOR);
        if self.0.len() >= MOST_OPEN
            && let Some(oldest) = self.0.iter().min_by_key(|(_, open)| open.at)
        {
            let oldest = *oldest.0;
            self.0.remove(&oldest);
        }
        self.0.entry(key).or_insert_with(|| Open {
            prompt: None,
            tool_use: None,
            attempts: Vec::new(),
            captured: None,
            at: now,
        })
    }

    fn asked(&mut self, key: AskedFor, attempt: Uuid, now: Instant) -> Option<RequestId> {
        let open = self.open(key, now);
        if open.captured.is_none() {
            open.attempts.push(attempt);
        }
        open.captured
    }

    fn captured(&mut self, key: AskedFor, capture: RequestId, now: Instant) -> Vec<Uuid> {
        let open = self.open(key, now);
        if open.captured.is_some() {
            return Vec::new();
        }
        open.captured = Some(capture);
        std::mem::take(&mut open.attempts)
    }

    fn carried(&self, key: AskedFor) -> Option<String> {
        self.0.get(&key)?.tool_use.clone()
    }

    fn results_in(&self, session: &str, tool_uses: &[&str]) -> Vec<AskedFor> {
        self.0
            .iter()
            .filter(|(_, open)| open.captured.is_none())
            .filter_map(|(key, open)| {
                let tool_use = open.tool_use.as_deref()?;
                let is_here = tool_uses.contains(&tool_use) && *key == result_of(session, tool_use);
                is_here.then_some(*key)
            })
            .collect()
    }

    fn prompts_in(&mut self, session: &str, said: &[String]) -> Vec<AskedFor> {
        let waiting: Vec<(AskedFor, String)> = self
            .0
            .iter()
            .filter(|(_, open)| open.captured.is_none())
            .filter_map(|(key, open)| {
                let prompt = open.prompt.as_ref()?;
                (prompt.session == session).then(|| (*key, prompt.text.clone()))
            })
            .collect();
        let same: Vec<&(AskedFor, String)> = waiting
            .iter()
            .filter(|(_, text)| said.contains(text))
            .collect();
        let found = if same.is_empty() {
            waiting
                .iter()
                .filter(|(_, text)| said.iter().any(|said| stands_in(text, said)))
                .collect()
        } else {
            same
        };
        let (one, several): (Vec<_>, Vec<_>) = found.iter().copied().partition(|(key, text)| {
            !found
                .iter()
                .any(|(other, longer)| other != key && (longer == text || stands_in(text, longer)))
        });
        for (key, _) in several {
            self.0.remove(key);
        }
        one.into_iter().map(|(key, _)| *key).collect()
    }
}

static LEDGER: LazyLock<Mutex<Ledger>> = LazyLock::new(Mutex::default);

fn ledger() -> MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn opened(session: &str, prompt: &str) {
    let key = now();
    let text = whole_lines(prompt);
    if matches!(key, AskedFor::Prompt(_)) && !text.is_empty() {
        ledger().open(key, Instant::now()).prompt = Some(Prompt {
            session: session.to_owned(),
            text,
        });
    }
}

pub fn after_tool(session: &str, tool_use: Option<&str>) -> AskedFor {
    let Some(tool_use) = tool_use.filter(|id| is_an_id(id)) else {
        return AskedFor::Nothing;
    };
    let key = result_of(session, tool_use);
    ledger().open(key, Instant::now()).tool_use = Some(tool_use.to_owned());
    key
}

pub fn asked(persist: &PersistHandle, attempt: Option<Uuid>) {
    let key = now();
    let Some(attempt) = attempt.filter(|_| key != AskedFor::Nothing) else {
        return;
    };
    let (captured, carried) = {
        let mut ledger = ledger();
        let captured = ledger.asked(key, attempt, Instant::now());
        (captured, ledger.carried(key))
    };
    if let Some(capture) = captured {
        link(persist, vec![attempt], (key, capture), carried);
    }
}

pub fn request_captured(persist: &PersistHandle, pipeline: RequestId, capture: RequestId) {
    let key = AskedFor::Request(pipeline);
    let attempts = ledger().captured(key, capture, Instant::now());
    link(persist, attempts, (key, capture), None);
}

pub fn results_captured(
    persist: &PersistHandle,
    session: &str,
    tool_uses: &[&str],
    capture: RequestId,
) {
    let found: Vec<(AskedFor, Vec<Uuid>, Option<String>)> = {
        let mut ledger = ledger();
        ledger
            .results_in(session, tool_uses)
            .into_iter()
            .map(|key| {
                let attempts = ledger.captured(key, capture, Instant::now());
                (key, attempts, ledger.carried(key))
            })
            .collect()
    };
    for (key, attempts, carried) in found {
        link(persist, attempts, (key, capture), carried);
    }
}

pub fn prompt_captured(persist: &PersistHandle, session: &str, said: &[&str], capture: RequestId) {
    let said: Vec<String> = said
        .iter()
        .map(|text| whole_lines(text))
        .filter(|text| !text.is_empty())
        .collect();
    let found: Vec<(AskedFor, Vec<Uuid>)> = {
        let mut ledger = ledger();
        ledger
            .prompts_in(session, &said)
            .into_iter()
            .map(|key| (key, ledger.captured(key, capture, Instant::now())))
            .collect()
    };
    for (key, attempts) in found {
        link(persist, attempts, (key, capture), None);
    }
}

fn link(
    persist: &PersistHandle,
    attempts: Vec<Uuid>,
    (key, capture): (AskedFor, RequestId),
    carried: Option<String>,
) {
    if attempts.is_empty() {
        return;
    }
    persist.after_request_row(
        capture,
        Box::new(move |persist, request_id| {
            Box::pin(async move {
                let written = write(&persist, &attempts, (request_id, key.code()), carried.as_deref()).await;
                if let Err(error) = written {
                    tracing::warn!(request_id, %error, "the request of a decision was not recorded");
                }
            })
        }),
    );
}

async fn write(
    persist: &PersistHandle,
    attempts: &[Uuid],
    (request_id, how): (i64, &'static str),
    carried: Option<&str>,
) -> Result<u64, PersistError> {
    crate::metrics::time_db("write_attempt_requests", async move {
        Ok(sqlx::query(include_str!("sql/attempt_requests.sql"))
            .bind(attempts)
            .bind(request_id)
            .bind(how)
            .bind(carried)
            .execute(persist.pool())
            .await?
            .rows_affected())
    })
    .await
}

#[cfg(test)]
#[path = "asked_for_tests.rs"]
mod tests;
