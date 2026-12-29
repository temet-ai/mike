use chrono::TimeZone;

use super::*;
use crate::llm::OpenRouterClient;
use crate::llm::link_state;
use crate::llm::model_ref::Provider;
use crate::llm::side_call::SideCallChain;
use crate::machine_state::{Capabilities, Capability, CapabilityState as Probed};
use crate::mike_state::{Local, MikeState, evaluate};
use crate::settings::local_llm::without_marked_off;
use crate::state_store::LinkRow;
use crate::store::persistence::state::mike_now::MikeNowRow;

const LOCAL: &str = "local/fact-test";
const FALLBACK: &str = "google/fact-test";

fn route(skipped: Vec<SkippedModel>) -> CallRoute {
    CallRoute {
        runs_on: Some(FALLBACK.to_owned()),
        runs_locally: false,
        skipped,
        fallback_limit: 60,
    }
}

fn window(used: u32, next_call_at: Option<DateTime<Utc>>) -> FallbackWindow {
    FallbackWindow {
        limit: 60,
        used,
        wait_secs: 0,
        next_call_at,
    }
}

fn left_out_since(since: Option<DateTime<Utc>>) -> SkippedModel {
    SkippedModel {
        position: 0,
        model: LOCAL.to_owned(),
        reason: "the local LLM: unreachable: connect".to_owned(),
        since,
    }
}

#[test]
fn fact_names_the_model_in_use_and_the_one_left_out() {
    let now = Utc::now();
    let since = Utc.with_ymd_and_hms(2026, 12, 13, 20, 20, 0).single();
    let fact = running(
        &route(vec![left_out_since(since)]),
        Some(&window(3, None)),
        now,
    );
    assert_eq!(fact.state, CapabilityState::Degraded);
    assert!(fact.is_problem() && !fact.counts());
    assert_eq!(
        fact.detail,
        "Side calls run on google/fact-test. The first model, local/fact-test, is left out \
         since 2026-12-13 20:20 UTC: the local LLM: unreachable: connect."
    );
}

#[test]
fn fact_says_when_the_hourly_allowance_is_used_up() {
    let at = Utc.with_ymd_and_hms(2026, 12, 17, 9, 5, 0).single();
    let fact = running(&route(Vec::new()), Some(&window(60, at)), Utc::now());
    assert_eq!(fact.state, CapabilityState::Degraded);
    assert_eq!(
        fact.detail,
        "Side calls run on google/fact-test. The shared allowance of 60 fallback calls an hour \
         is used up; the next one is allowed at 2026-12-17 09:05 UTC."
    );
}

#[test]
fn fact_is_active_when_the_first_model_runs_and_off_with_the_toggle() {
    let now = Utc::now();
    let first = running(&route(Vec::new()), Some(&window(59, None)), now);
    assert_eq!(first.state, CapabilityState::Active);
    assert_eq!(off(now).state, CapabilityState::Off);
    assert_eq!(off(now).id, first.id);
}

#[test]
fn fact_with_every_model_paused_is_a_problem() {
    let paused = CallRoute {
        runs_on: None,
        ..route(vec![left_out_since(None)])
    };
    let fact = running(&paused, None, Utc::now());
    assert!(fact.is_problem());
    assert!(
        fact.detail
            .starts_with("No side-call model can run on this machine now. The first model"),
        "{}",
        fact.detail
    );
}

#[test]
fn fact_names_a_healthy_local_model_whose_breaker_is_open() {
    let now = Utc::now();
    let since = now - chrono::Duration::minutes(7);
    link_state::save(
        &link_state::side_call_key(LOCAL),
        LinkRow {
            failures: 3,
            failing_since: Some(since),
            open_until: Some(now + chrono::Duration::minutes(5)),
            cooldown_ms: Some(300_000),
            last_failure: Some(serde_json::json!({ "message": "LLM request timed out" })),
            ..LinkRow::default()
        },
    );
    let healthy = probed(now, &[]);
    let chain = SideCallChain::from_models(
        &[LOCAL.to_owned(), FALLBACK.to_owned()],
        &healthy,
        |model| OpenRouterClient::new("sk-test".to_owned(), model.to_owned(), None, None).ok(),
    );

    let fact = running(&chain.call_route(), Some(&window(0, None)), now);

    assert_eq!(fact.state, CapabilityState::Degraded);
    let expected = format!(
        "Side calls run on {FALLBACK}. The first model, {LOCAL}, is left out since {}: paused until ",
        since.format(TIME)
    );
    assert!(fact.detail.starts_with(&expected), "{}", fact.detail);
    assert!(
        fact.detail.contains("LLM request timed out"),
        "{}",
        fact.detail
    );
}

fn probed(now: DateTime<Utc>, failing: &[Capability]) -> Capabilities {
    Capabilities::from_rows(
        Provider::ALL
            .into_iter()
            .map(Capability::Provider)
            .chain(Capability::PROBED)
            .map(|capability| {
                let ok = !failing.contains(&capability);
                let state = Probed {
                    ok,
                    detail: (!ok).then(|| "unreachable: connect".to_owned()),
                    checked_at: now,
                    since: now,
                };
                (capability.as_str().to_owned(), state)
            }),
    )
}

const UNREACHABLE: &str = "local/unreachable-test";
const NEXT: &str = "claude/next-test";

fn notices_with(models: &[String], off: &[String]) -> (CallRoute, Vec<String>) {
    let now = Utc::now();
    let chain = SideCallChain::from_models(
        &without_marked_off(models, off),
        &probed(now, &[Capability::LocalLlmEndpoint]),
        |model| OpenRouterClient::new("sk-test".to_owned(), model.to_owned(), None, None).ok(),
    );
    let route = chain.call_route();
    let mut local = Local::default();
    local.note(
        running(&route, Some(&window(0, None)), now),
        links_accounted_for(models, off, Some(&route)),
    );
    let machine = uuid::Uuid::new_v4();
    let state = MikeState {
        read_at: Some(now),
        machine: Some(machine),
        machines: vec![MikeNowRow {
            links: serde_json::json!([
                {"link": "provider:local", "condition": "unreachable", "detail": "connect"},
                {"link": "provider:agy", "condition": "logged_out", "detail": "signed out"},
            ]),
            ..MikeNowRow::for_tests(machine)
        }],
        ..MikeState::default()
    };
    let notices = evaluate(&state, &local, now)
        .notices
        .into_iter()
        .filter(|fact| ["link", "side_calls"].contains(&fact.id))
        .map(|fact| fact.detail)
        .collect();
    (route, notices)
}

#[test]
fn model_marked_off_is_skipped_without_a_notice() {
    let models = [UNREACHABLE.to_owned(), NEXT.to_owned()];
    let (route, notices) = notices_with(&models, &[UNREACHABLE.to_owned()]);
    assert_eq!(route.runs_on.as_deref(), Some(NEXT));
    assert_eq!(route.skipped, Vec::new());
    assert_eq!(notices, ["LLM link provider:agy is logged out"]);
}

#[test]
fn unreachable_model_that_is_not_marked_gives_one_notice() {
    let models = [UNREACHABLE.to_owned(), NEXT.to_owned()];
    let (route, notices) = notices_with(&models, &[]);
    assert_eq!(route.runs_on.as_deref(), Some(NEXT));
    let about_local: Vec<&String> = notices
        .iter()
        .filter(|detail| detail.contains("local"))
        .collect();
    assert_eq!(about_local.len(), 1, "{notices:?}");
    assert!(
        about_local[0].contains("The first model, local/unreachable-test, is left out"),
        "{notices:?}"
    );
    assert!(notices.iter().any(|detail| detail.contains("provider:agy")));
}

#[test]
fn provider_link_is_accounted_for_only_when_all_its_models_are_marked() {
    let models = ["local/a", "local/b", NEXT].map(str::to_owned);
    let off = |marked: &[&str]| -> Vec<String> {
        let marked: Vec<String> = marked.iter().map(|model| (*model).to_owned()).collect();
        links_accounted_for(&models, &marked, None)
            .into_iter()
            .collect()
    };
    assert!(off(&[]).is_empty());
    assert!(off(&["local/a"]).is_empty());
    assert_eq!(off(&["local/a", "local/b"]), ["provider:local"]);
}

#[test]
fn a_model_that_answers_again_gives_its_provider_link_back() {
    let now = Utc::now();
    let mut local = Local::default();
    let models = [LOCAL.to_owned(), FALLBACK.to_owned()];
    let down = route(vec![left_out_since(None)]);
    let back = route(Vec::new());
    for (seen, accounted) in [(&down, true), (&back, false)] {
        local.note(
            running(seen, None, now),
            links_accounted_for(&models, &[], Some(seen)),
        );
        assert_eq!(local.accounts_for("provider:local"), accounted);
    }
}
