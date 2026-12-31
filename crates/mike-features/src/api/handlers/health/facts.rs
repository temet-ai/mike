use chrono::{DateTime, Utc};

use super::ProbeState;
use crate::db_cost::report::DEGRADED_FIX;
use crate::mike_state::{Fact, local};
use crate::web_base::capability::CapabilityState;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probes {
    pub persistence_enabled: bool,
    pub persistence: Option<ProbeState>,
    pub capture_stalled: bool,
    pub capture_fix: Option<String>,
    pub embedding_available: bool,
    pub embedding: Option<ProbeState>,
    pub embedding_url: String,
    pub llm_failures: u32,
    pub llm_failures_degrade: bool,
    pub judge_backlog: bool,
    pub capture_gap: bool,
    pub database_load: Option<String>,
    pub vector_models: Option<super::vector_models::VectorModelsProbe>,
    pub rerank_failing_since: Option<DateTime<Utc>>,
}

const RERANK_MAY_FAIL_FOR: chrono::Duration = chrono::Duration::minutes(10);

fn fact(id: &'static str, label: &'static str, now: DateTime<Utc>) -> Fact {
    Fact {
        id,
        label,
        state: CapabilityState::Active,
        affects_sessions: true,
        known: true,
        detail: String::new(),
        fix: String::new(),
        href: None,
        observed_at: now,
    }
}

fn problem(base: Fact, state: CapabilityState, detail: String, fix: &str) -> Fact {
    Fact {
        state,
        detail,
        fix: fix.to_owned(),
        ..base
    }
}

pub fn persistence(probes: &Probes, outage: Option<&str>, now: DateTime<Utc>) -> Option<Fact> {
    let base = fact("persistence", "Persistence", now);
    if !probes.persistence_enabled {
        return Some(Fact {
            state: CapabilityState::Off,
            detail: "Persistence is disabled (MIKE_PERSIST_ENABLED=0) — running ephemeral, in-memory only"
                .to_owned(),
            fix: "Set MIKE_PERSIST_ENABLED=1 and configure MIKE_DATABASE_URL".to_owned(),
            ..base
        });
    }
    let reachable = probes.persistence?;
    let fix = "Check that Postgres is reachable at the configured MIKE_DATABASE_URL";
    Some(if reachable != ProbeState::Ok {
        problem(
            base,
            CapabilityState::Degraded,
            "The database does not answer this process; captures are failing".to_owned(),
            fix,
        )
    } else if let Some(reason) = outage {
        problem(
            base,
            CapabilityState::Degraded,
            format!("Capture outage: {reason}"),
            fix,
        )
    } else if probes.capture_stalled {
        let fix = probes.capture_fix.clone().unwrap_or_default();
        problem(
            base,
            CapabilityState::Degraded,
            "Requests are arriving but captures are not being written".to_owned(),
            &fix,
        )
    } else {
        Fact {
            detail: "Connected to Postgres; sessions are captured to durable storage".to_owned(),
            ..base
        }
    })
}

pub fn embedding(probes: &Probes, now: DateTime<Utc>) -> Option<Fact> {
    let base = fact("semantic_recall", "Semantic recall", now);
    if !probes.embedding_available {
        return Some(Fact {
            state: CapabilityState::Off,
            detail: "Semantic recall is disabled via embedding.enabled".to_owned(),
            fix: "Enable embedding.enabled at /settings/embedding".to_owned(),
            ..base
        });
    }
    let reachable = probes.embedding?;
    let url = &probes.embedding_url;
    Some(if reachable == ProbeState::Ok {
        Fact {
            detail: format!("Semantic recall active against the embedding server at {url}"),
            ..base
        }
    } else {
        problem(
            base,
            CapabilityState::Degraded,
            format!(
                "Embedding server at {url} is unreachable; recall falls back to full-text search"
            ),
            &format!("Check that the embedding server is running at {url}"),
        )
    })
}

pub fn others(probes: &Probes, now: DateTime<Utc>) -> Vec<Fact> {
    let mut found = Vec::new();
    let failing = probes.llm_failures > 0;
    let steering = Fact {
        affects_sessions: probes.llm_failures_degrade,
        ..fact("steering_failures", "Steering calls", now)
    };
    found.push(if failing {
        problem(
            steering,
            CapabilityState::Degraded,
            format!("{} consecutive steering call failures", probes.llm_failures),
            "See the steering capability row for the last failure and its fix",
        )
    } else {
        steering
    });
    found.push(flag(
        fact("capture_gap", "Capture gap", now),
        probes.capture_gap,
        "Sessions are active but their requests are not being captured",
    ));
    found.push(flag(
        Fact {
            affects_sessions: false,
            ..fact("judge_backlog", "Judge backlog", now)
        },
        probes.judge_backlog,
        "Closed turns are waiting longer than expected for a judge verdict",
    ));
    found.push(database_load(probes, now));
    found.push(rerank(probes, now));
    found
}

fn database_load(probes: &Probes, now: DateTime<Utc>) -> Fact {
    let base = Fact {
        affects_sessions: false,
        ..fact("database_load", "Database load", now)
    };
    match &probes.database_load {
        Some(notice) => problem(
            base,
            CapabilityState::Degraded,
            notice.clone(),
            DEGRADED_FIX,
        ),
        None => base,
    }
}

fn rerank(probes: &Probes, now: DateTime<Utc>) -> Fact {
    let base = Fact {
        affects_sessions: false,
        ..fact("reranker", "Reranker", now)
    };
    match probes.rerank_failing_since {
        Some(since) if now - since > RERANK_MAY_FAIL_FOR => problem(
            base,
            CapabilityState::Degraded,
            format!(
                "The reranker has answered no search for {} minutes; searches keep their plain order",
                (now - since).num_minutes()
            ),
            "See the rerank object of /api/health for its last error; on the machine that hosts it, `mike setup rerank` writes its units again",
        ),
        _ => base,
    }
}

fn flag(base: Fact, raised: bool, detail: &str) -> Fact {
    if raised {
        problem(base, CapabilityState::Degraded, detail.to_owned(), "")
    } else {
        base
    }
}

pub fn note(probes: &Probes, now: DateTime<Utc>) {
    let outage = super::capture_outage::current().and_then(|reading| reading.down_reason);
    let facts = [
        persistence(probes, outage.as_deref(), now),
        embedding(probes, now),
        probes
            .vector_models
            .as_ref()
            .and_then(|probe| super::vector_models::vector_models_fact(probe, now)),
    ];
    for found in facts.into_iter().flatten().chain(others(probes, now)) {
        local::note(found);
    }
}

pub fn note_settled(persistence_enabled: bool, embedding_available: bool) {
    let probes = Probes {
        persistence_enabled,
        embedding_available,
        ..Probes::default()
    };
    let now = Utc::now();
    for found in [persistence(&probes, None, now), embedding(&probes, now)]
        .into_iter()
        .flatten()
    {
        local::note(found);
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
