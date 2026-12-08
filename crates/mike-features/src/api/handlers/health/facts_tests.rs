use super::*;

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

#[test]
fn compute_health_status_counts_only_session_facts() {
    assert_eq!(
        super::super::compute_health_status(&local_of(&healthy())),
        "ok"
    );
    let noticed = Probes {
        judge_backlog: true,
        database_load: true,
        ..healthy()
    };
    assert_eq!(
        super::super::compute_health_status(&local_of(&noticed)),
        "ok"
    );
    let failing_llm_quietly = Probes {
        llm_failures: 4,
        llm_failures_degrade: false,
        ..healthy()
    };
    assert_eq!(
        super::super::compute_health_status(&local_of(&failing_llm_quietly)),
        "ok"
    );
    let down = Probes {
        persistence: Some(ProbeState::Failed),
        ..healthy()
    };
    assert_eq!(
        super::super::compute_health_status(&local_of(&down)),
        "degraded"
    );
    let no_embedder = Probes {
        embedding: Some(ProbeState::TimedOut),
        ..healthy()
    };
    assert_eq!(
        super::super::compute_health_status(&local_of(&no_embedder)),
        "degraded"
    );
    let embedding_off = Probes {
        embedding_available: false,
        embedding: None,
        ..healthy()
    };
    assert_eq!(
        super::super::compute_health_status(&local_of(&embedding_off)),
        "ok"
    );
}

#[test]
fn an_announced_outage_degrades_persistence_even_when_the_probe_answers() {
    let fact = persistence(&healthy(), Some("captures are not being saved"), Utc::now());
    assert_eq!(fact.map(|fact| fact.state), Some(CapabilityState::Degraded));
}
