use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::ledger::{AgentEntry, Ledger};

pub const STALLED_AFTER_MINUTES: i64 = 15;
pub const LANDED_POLLING_AFTER_MINUTES: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attention {
    pub kind: &'static str,
    pub subject: String,
    pub since: DateTime<Utc>,
    pub message: String,
}

fn quiet_since(last: DateTime<Utc>, minutes: i64, now: DateTime<Utc>) -> bool {
    last < now - Duration::minutes(minutes)
}

pub fn assess(ledger: &Ledger, now: DateTime<Utc>) -> Vec<Attention> {
    ledger
        .agents
        .iter()
        .filter_map(|agent| agent_attention(agent, now))
        .collect()
}

pub fn next_change(ledger: &Ledger, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let stalled = Duration::minutes(STALLED_AFTER_MINUTES);
    let landed = Duration::minutes(LANDED_POLLING_AFTER_MINUTES);
    ledger
        .agents
        .iter()
        .flat_map(|agent| {
            let last = agent.last_request_at.unwrap_or(agent.launched_at);
            let pushes = agent.git.pushes.iter().map(move |push| push.at + landed);
            std::iter::once(last + stalled).chain(pushes)
        })
        .filter(|t| *t >= now)
        .min()
}

fn label(description: Option<&String>) -> String {
    description.map(|d| format!(" ({d})")).unwrap_or_default()
}

fn agent_attention(agent: &AgentEntry, now: DateTime<Utc>) -> Option<Attention> {
    let what = format!(
        "Agent {}{}",
        agent.agent_id,
        label(agent.description.as_ref())
    );
    let last = agent.last_request_at.unwrap_or(agent.launched_at);
    match agent.state.as_str() {
        "landed_polling" => landed_polling(agent, &what, now),
        "running" if quiet_since(last, STALLED_AFTER_MINUTES, now) => Some(Attention {
            kind: "agent_silent",
            subject: agent.agent_id.clone(),
            since: last,
            message: format!(
                "{what} is marked running but has made no request since {last}. \
                 Check whether it is blocked or should be stopped."
            ),
        }),
        _ => None,
    }
}

fn landed_polling(agent: &AgentEntry, what: &str, now: DateTime<Utc>) -> Option<Attention> {
    let last_push = agent.git.pushes.iter().max_by_key(|p| p.at)?;
    if !quiet_since(last_push.at, LANDED_POLLING_AFTER_MINUTES, now) {
        return None;
    }
    Some(Attention {
        kind: "landed_polling",
        subject: agent.agent_id.clone(),
        since: last_push.at,
        message: format!(
            "{what} pushed {} to {} at {} and is still running without editing anything. \
             Its work has landed; it is probably only polling.",
            last_push.range, last_push.target, last_push.at
        ),
    })
}
