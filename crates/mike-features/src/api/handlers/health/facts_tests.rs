use super::*;
use crate::config::db_cost::DbCostConfig;
use crate::db_cost::report::{DbCostReport, build, load_notice};
use crate::db_cost::snapshot::{Counters, Window};
use crate::mike_state::{Local, MikeState};
use crate::store::persistence::state::mike_now::MikeNowRow;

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
    Local {
        facts,
        ..Local::default()
    }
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
        database_load: Some("one slow statement".to_owned()),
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

const SLOW: i64 = 4242;
const LINE: f64 = 900.0;

fn cost_report(statements: &[(i64, i64, f64)]) -> DbCostReport {
    let to = Utc::now();
    let window = Window {
        from: to - chrono::Duration::hours(1),
        to,
        stats_reset: None,
        deltas: statements
            .iter()
            .map(|(id, calls, db_secs)| {
                let counters = Counters {
                    calls: *calls,
                    exec_ms: db_secs * 1000.0,
                    ..Counters::default()
                };
                (*id, counters)
            })
            .collect(),
    };
    let config = DbCostConfig {
        total_alarm_db_secs_per_hour: LINE,
        ..DbCostConfig::default()
    };
    build(&window, None, &config, to)
}

fn load_fact(report: &DbCostReport) -> Fact {
    let probes = Probes {
        database_load: load_notice(report),
        ..healthy()
    };
    local_of(&probes).facts["database_load"].clone()
}

fn assert_names_the_statement_and_both_figures(report: &DbCostReport, total: &str) {
    assert!(!report.total_over_alarm);
    assert_eq!(report.offenders.len(), 1);
    let fact = load_fact(report);
    assert_eq!(fact.state, CapabilityState::Degraded);
    assert!(
        fact.detail.contains("statement 4242 ran"),
        "{}",
        fact.detail
    );
    let figures = format!("Total {total} database seconds an hour; alarm line 900.0");
    assert!(fact.detail.ends_with(&figures), "{}", fact.detail);
    for word in ["below", "over"] {
        assert!(!fact.detail.contains(word), "{word}: {}", fact.detail);
    }
    assert!(fact.fix.contains("/api/db-cost"), "{}", fact.fix);
}

#[test]
fn one_slow_statement_below_the_alarm_line_is_named_and_the_line_is_not() {
    let report = cost_report(&[(SLOW, 100, 137.0), (1, 400_000, 200.0), (2, 400_000, 200.0)]);
    assert_names_the_statement_and_both_figures(&report, "537.0");
}

#[test]
fn a_total_exactly_at_the_alarm_line_is_given_as_two_figures() {
    let report = cost_report(&[(SLOW, 100, 900.0)]);
    assert_eq!(report.db_secs_per_hour, LINE);
    assert_names_the_statement_and_both_figures(&report, "900.0");
}

#[test]
fn a_total_over_the_alarm_line_says_so_with_both_figures() {
    let fact = load_fact(&cost_report(&[(SLOW, 100, 900.4)]));
    assert_eq!(
        fact.detail,
        "Database cost is over its alarm line: 900.4 database seconds an hour, and the line is 900.0"
    );
}

#[test]
fn every_slow_statement_is_named_and_the_costliest_described() {
    let fact = load_fact(&cost_report(&[(7, 100, 100.0), (SLOW, 100, 250.0)]));
    assert!(
        fact.detail
            .starts_with("2 database statements exceed their own limits (4242, 7); the costliest: statement 4242 ran"),
        "{}",
        fact.detail
    );
}

#[test]
fn a_report_that_is_fine_gives_no_notice() {
    let report = cost_report(&[(1, 400_000, 200.0)]);
    assert_eq!(load_notice(&report), None);
    assert_eq!(load_fact(&report).state, CapabilityState::Active);
}

#[test]
fn a_stored_high_row_beside_the_report_makes_no_second_notice() {
    let machine = uuid::Uuid::new_v4();
    let state = MikeState {
        read_at: Some(Utc::now()),
        machine: Some(machine),
        machines: vec![MikeNowRow {
            dependencies: serde_json::json!([
                {"dependency": "database_load", "condition": "high", "scope": ""}
            ]),
            ..MikeNowRow::for_tests(machine)
        }],
        ..MikeState::default()
    };
    let count = |report: &DbCostReport| {
        let probes = Probes {
            database_load: load_notice(report),
            ..healthy()
        };
        crate::mike_state::evaluate(&state, &local_of(&probes), Utc::now())
            .notices
            .iter()
            .filter(|fact| fact.id == "database_load")
            .count()
    };
    assert_eq!(count(&cost_report(&[(SLOW, 100, 1200.0)])), 1);
    assert_eq!(count(&cost_report(&[(1, 400_000, 200.0)])), 0);
}
