use super::*;
use crate::mike_state::Local;

fn healthy() -> Probes {
    Probes {
        persistence_enabled: true,
        persistence: Some(ProbeState::Ok),
        embedding_available: true,
        embedding: Some(ProbeState::Ok),
        embedding_url: "http://embedder".to_owned(),
        ..Probes::default()
    }
}

fn local_of(probes: &Probes) -> Local {
    let now = Utc::now();
    let facts = [persistence(probes, None, now), embedding(probes, now)]
        .into_iter()
        .flatten()
        .chain(others(probes, now))
        .map(|fact| (fact.id, fact))
        .collect();
    Local { facts }
}

fn compute_health_status(local: &Local) -> &'static str {
    let state = crate::mike_state::cache().current();
    crate::mike_state::evaluate(&state, local, Utc::now()).status
}

#[test]
fn compute_health_status_counts_only_session_facts() {
    assert_eq!(compute_health_status(&local_of(&healthy())), "ok");
    let noticed = Probes {
        judge_backlog: true,
        database_load: true,
        ..healthy()
    };
    assert_eq!(compute_health_status(&local_of(&noticed)), "ok");
    let failing_llm_quietly = Probes {
        llm_failures: 4,
        llm_failures_degrade: false,
        ..healthy()
    };
    assert_eq!(compute_health_status(&local_of(&failing_llm_quietly)), "ok");
    let down = Probes {
        persistence: Some(ProbeState::Failed),
        ..healthy()
    };
    assert_eq!(compute_health_status(&local_of(&down)), "degraded");
    let no_embedder = Probes {
        embedding: Some(ProbeState::TimedOut),
        ..healthy()
    };
    assert_eq!(compute_health_status(&local_of(&no_embedder)), "degraded");
    let embedding_off = Probes {
        embedding_available: false,
        embedding: None,
        ..healthy()
    };
    assert_eq!(compute_health_status(&local_of(&embedding_off)), "ok");
    let capture_gap = Probes {
        capture_gap: true,
        ..healthy()
    };
    assert_eq!(compute_health_status(&local_of(&capture_gap)), "degraded");
}

#[test]
fn an_announced_outage_degrades_persistence_even_when_the_probe_answers() {
    let fact = persistence(&healthy(), Some("captures are not being saved"), Utc::now());
    assert_eq!(fact.map(|fact| fact.state), Some(CapabilityState::Degraded));
}

#[test]
fn a_reranker_that_failed_every_search_for_ten_minutes_is_named_and_the_status_stays() {
    let failing_for = |minutes: i64| Probes {
        rerank_failing_since: Some(Utc::now() - chrono::Duration::minutes(minutes)),
        ..healthy()
    };
    let state_of = |probes: &Probes| {
        let local = local_of(probes);
        assert_eq!(compute_health_status(&local), "ok");
        local.facts["reranker"].clone()
    };
    assert_eq!(state_of(&healthy()).state, CapabilityState::Active);
    assert_eq!(state_of(&failing_for(9)).state, CapabilityState::Active);
    let named = state_of(&failing_for(25));
    assert_eq!(named.state, CapabilityState::Degraded);
    assert!(named.detail.contains("25 minutes"), "{}", named.detail);
    assert!(named.fix.contains("mike setup rerank"), "{}", named.fix);
}
