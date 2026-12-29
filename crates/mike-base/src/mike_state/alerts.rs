use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::cache::{MikeState, RolesAt, not_known_since};
use super::credit::{self, Credit};
use super::local::{Fact, Local};
use crate::llm::claude::account;
use crate::llm::link_state::CLAUDE_ACCOUNT;
use crate::store::persistence::state::mike_now::MikeNowRow;
use crate::web_base::capability::CapabilityState;

pub const OK: &str = "ok";
pub const DEGRADED: &str = "degraded";

pub const SESSION_LINKS: [&str; 1] = [crate::llm::link_state::STEERING];
const ACCOUNT_REFUSED: &str = "account_refused";
const OUR_MODEL_FIX: &str = "Check that the model's server runs and that this machine reaches the \
                             address in the setting local_answers.url";
pub const FLAGGED_ROLE_STATUSES: [&str; 6] = [
    "stopped",
    "holder_down",
    "held_by_nobody",
    "retired",
    "lease_expired",
    "not_admitted",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alerts {
    pub status: &'static str,
    pub alerts: Vec<Fact>,
    pub notices: Vec<Fact>,
    pub facts: Vec<Fact>,
}

impl Alerts {
    pub fn fact(&self, id: &str) -> Option<&Fact> {
        self.facts.iter().find(|fact| fact.id == id)
    }
}

pub fn evaluate(state: &MikeState, local: &Local, now: DateTime<Utc>) -> Alerts {
    let mut facts: Vec<Fact> = local.facts.values().cloned().collect();
    if local.fact("persistence").is_none() {
        facts.push(database_unknown(now));
    }
    if local.fact("semantic_recall").is_none() {
        facts.push(embedding_unknown(now));
    }
    facts.push(credit_fact(state, now));
    if let Some(machine) = state.this_machine() {
        facts.extend(link_facts(machine, now));
        facts.extend(load_facts(machine, now));
        facts.extend(boot_facts(machine, now));
    }
    facts.extend(claude_account_fact(state, now));
    facts.extend(role_facts(state, now));
    let alerts: Vec<Fact> = facts.iter().filter(|fact| fact.counts()).cloned().collect();
    let notices = facts
        .iter()
        .filter(|fact| !fact.counts() && (fact.is_problem() || !fact.known))
        .cloned()
        .collect();
    Alerts {
        status: if alerts.is_empty() { OK } else { DEGRADED },
        alerts,
        notices,
        facts,
    }
}

fn fact(id: &'static str, label: &'static str, state: CapabilityState, now: DateTime<Utc>) -> Fact {
    Fact {
        id,
        label,
        state,
        affects_sessions: false,
        known: true,
        detail: String::new(),
        fix: String::new(),
        observed_at: now,
    }
}

fn database_unknown(now: DateTime<Utc>) -> Fact {
    Fact {
        known: false,
        affects_sessions: true,
        detail: "The database has not been probed since this process started".to_owned(),
        ..fact("persistence", "Persistence", CapabilityState::Active, now)
    }
}

fn embedding_unknown(now: DateTime<Utc>) -> Fact {
    Fact {
        known: false,
        affects_sessions: true,
        detail: "The embedding server has not been probed since this process started".to_owned(),
        ..fact(
            "semantic_recall",
            "Semantic recall",
            CapabilityState::Active,
            now,
        )
    }
}

fn credit_fact(state: &MikeState, now: DateTime<Utc>) -> Fact {
    let mut scopes: BTreeSet<String> = credit_rows(state.this_machine())
        .filter_map(|row| row["scope"].as_str().map(str::to_owned))
        .collect();
    scopes.extend(credit::local_scopes());
    let out = scopes.into_iter().find(|scope| {
        credit::effective(credit::newest(state, scope), now) == Some(Credit::OutOfCredit)
    });
    let base = fact("llm_credit", "LLM credit", CapabilityState::Active, now);
    match out {
        Some(scope) => Fact {
            state: CapabilityState::Degraded,
            affects_sessions: true,
            detail: format!(
                "OpenRouter answered 402 (out of credit) for key scope {scope} in the last 15 minutes; \
                 paid OpenRouter calls on that key are held and side calls hand off to the next link"
            ),
            fix: "Top up OpenRouter credit or switch the key at /settings/integrations".to_owned(),
            ..base
        },
        None => Fact {
            affects_sessions: true,
            detail: "No OpenRouter key is out of credit".to_owned(),
            ..base
        },
    }
}

fn credit_rows(machine: Option<&MikeNowRow>) -> impl Iterator<Item = &Value> {
    machine
        .and_then(|row| row.dependencies.as_array())
        .into_iter()
        .flatten()
        .filter(|row| row["dependency"] == credit::DEPENDENCY)
}

fn link_facts(machine: &MikeNowRow, now: DateTime<Utc>) -> Vec<Fact> {
    machine
        .links
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|link| {
            let name = link["link"].as_str()?;
            let condition = link["condition"].as_str()?;
            if matches!(condition, "answering" | "unknown" | ACCOUNT_REFUSED)
                || name == CLAUDE_ACCOUNT
            {
                return None;
            }
            let session = SESSION_LINKS.contains(&name);
            let (detail, fix) = if name == crate::llm::link_state::DECISIONS {
                (
                    "mike's own decision model does not answer".to_owned(),
                    OUR_MODEL_FIX.to_owned(),
                )
            } else {
                (
                    format!("LLM link {name} is {}", condition.replace('_', " ")),
                    link["detail"].as_str().unwrap_or_default().to_owned(),
                )
            };
            Some(Fact {
                state: CapabilityState::Degraded,
                affects_sessions: session,
                detail,
                fix,
                ..fact(
                    if session { "link:steering" } else { "link" },
                    "LLM link",
                    CapabilityState::Degraded,
                    now,
                )
            })
        })
        .collect()
}

struct RefusedMachine {
    name: String,
    since: Option<DateTime<Utc>>,
    answer: Option<String>,
}

impl RefusedMachine {
    fn named(&self) -> String {
        match self.since {
            Some(since) => format!("{} (since {})", self.name, account::since_text(since)),
            None => self.name.clone(),
        }
    }
}

fn refused_machine(machine: &MikeNowRow) -> Option<RefusedMachine> {
    let link = machine
        .links
        .as_array()?
        .iter()
        .find(|link| link["link"] == CLAUDE_ACCOUNT)?;
    let since = link["failing_since"]
        .as_str()
        .and_then(|since| since.parse::<DateTime<Utc>>().ok());
    let refused = link["condition"] == ACCOUNT_REFUSED;
    if !refused && since.is_none() {
        return None;
    }
    Some(RefusedMachine {
        name: machine
            .name
            .clone()
            .unwrap_or_else(|| machine.machine_uuid.to_string()),
        since,
        answer: link["detail"]
            .as_str()
            .filter(|_| refused)
            .map(str::to_owned),
    })
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn refusals_in_words(refused: &[RefusedMachine]) -> String {
    let answers: BTreeSet<Option<&str>> = refused.iter().map(|m| m.answer.as_deref()).collect();
    let sentences: Vec<String> = answers
        .into_iter()
        .map(|answer| {
            let machines: Vec<String> = refused
                .iter()
                .filter(|machine| machine.answer.as_deref() == answer)
                .map(RefusedMachine::named)
                .collect();
            let said = answer.map_or_else(String::new, |said| {
                format!(" Claude's answer: {}", account::closed(said))
            });
            format!(
                "Claude has refused the account on {}.{said}",
                listed(&machines)
            )
        })
        .collect();
    sentences.join(" ")
}

fn claude_account_fact(state: &MikeState, now: DateTime<Utc>) -> Option<Fact> {
    let refused: Vec<RefusedMachine> = state
        .machines
        .iter()
        .filter(|machine| machine.up)
        .filter_map(refused_machine)
        .collect();
    if refused.is_empty() {
        return None;
    }
    let names: Vec<String> = refused.iter().map(|machine| machine.name.clone()).collect();
    Some(Fact {
        affects_sessions: true,
        detail: refusals_in_words(&refused),
        fix: account::linked_fix_on(&listed(&names)),
        ..fact(
            "claude_account",
            "Claude account",
            CapabilityState::Degraded,
            now,
        )
    })
}

fn load_facts(machine: &MikeNowRow, now: DateTime<Utc>) -> Vec<Fact> {
    machine
        .dependencies
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["dependency"] == "database_load" && row["condition"] != "ok")
        .map(|row| Fact {
            detail: format!(
                "Database load is {}",
                row["condition"].as_str().unwrap_or("unknown")
            ),
            fix: "See /api/db-cost for the queries that cost the most".to_owned(),
            ..fact(
                "database_load",
                "Database load",
                CapabilityState::Degraded,
                now,
            )
        })
        .collect()
}

fn boot_facts(machine: &MikeNowRow, now: DateTime<Utc>) -> Vec<Fact> {
    let mut found = Vec::new();
    if machine
        .listener
        .as_deref()
        .is_some_and(|state| state != "connected")
    {
        found.push(Fact {
            detail:
                "The config listener is not connected; live setting changes are polled every 30 s"
                    .to_owned(),
            ..fact(
                "listener",
                "Config listener",
                CapabilityState::Degraded,
                now,
            )
        });
    }
    if machine.ledger_ahead == Some(true) {
        found.push(Fact {
            detail: "The migration ledger is ahead of this build".to_owned(),
            fix: "Deploy the newest build on this machine".to_owned(),
            ..fact("ledger", "Migration ledger", CapabilityState::Degraded, now)
        });
    }
    if machine
        .restart_pending
        .as_ref()
        .is_some_and(|keys| !keys.is_empty())
    {
        found.push(Fact {
            detail: "Settings that apply on restart changed since this process started".to_owned(),
            fix: "Restart mike to apply them".to_owned(),
            ..fact(
                "restart_pending",
                "Restart pending",
                CapabilityState::Degraded,
                now,
            )
        });
    }
    found
}

fn role_facts(state: &MikeState, now: DateTime<Utc>) -> Vec<Fact> {
    let base = fact("worker_role", "Worker role", CapabilityState::Degraded, now);
    let roles = match state.roles_at(now) {
        RolesAt::Known(roles) => roles,
        RolesAt::NotKnown { read_at } => {
            return vec![Fact {
                state: CapabilityState::Active,
                known: false,
                detail: not_known_since("Worker roles are", read_at),
                ..base
            }];
        }
    };
    roles
        .iter()
        .filter(|role| FLAGGED_ROLE_STATUSES.contains(&role.status.as_str()))
        .map(|role| Fact {
            detail: format!("Worker role {} is {}", role.role, role.status_in_words()),
            fix: "See /settings/workers".to_owned(),
            ..base.clone()
        })
        .collect()
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
