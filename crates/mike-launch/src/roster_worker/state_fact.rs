use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use crate::llm::link_state::provider_key;
use crate::llm::model_ref::ModelRef;
use crate::llm::side_call::{CallRoute, SkippedModel};
use crate::mike_state::local::Fact;
use crate::settings::local_llm::is_marked_off;
use crate::store::persistence::llm_admission::FallbackWindow;
use crate::web_base::capability::CapabilityState;

const TIME: &str = "%Y-%m-%d %H:%M UTC";

fn fact(state: CapabilityState, detail: String, fix: &str, now: DateTime<Utc>) -> Fact {
    Fact {
        id: "side_calls",
        label: "Side calls",
        state,
        affects_sessions: false,
        known: true,
        detail,
        fix: fix.to_owned(),
        href: None,
        observed_at: now,
    }
}

pub(super) fn off(now: DateTime<Utc>) -> Fact {
    fact(
        CapabilityState::Off,
        "Side calls are switched off".to_owned(),
        "",
        now,
    )
}

pub(super) fn running(
    route: &CallRoute,
    window: Option<&FallbackWindow>,
    now: DateTime<Utc>,
) -> Fact {
    let used_up = window.filter(|window| window.calls_left() == 0);
    let parts: Vec<String> = [
        Some(runs_on(route)),
        route.skipped.first().map(left_out),
        used_up.map(allowance_used),
    ]
    .into_iter()
    .flatten()
    .collect();
    let (state, fix) = if !route.skipped.is_empty() {
        (
            CapabilityState::Degraded,
            "Bring the first model back, or name it in side_calls.models_off at /settings",
        )
    } else if used_up.is_some() || route.runs_on.is_none() {
        (CapabilityState::Degraded, "")
    } else {
        (CapabilityState::Active, "")
    };
    fact(state, parts.join(" "), fix, now)
}

pub(super) fn links_accounted_for(
    models: &[String],
    off: &[String],
    route: Option<&CallRoute>,
) -> BTreeSet<String> {
    let mut all_off: BTreeMap<String, bool> = BTreeMap::new();
    for model in models {
        let marked = is_marked_off(model, off);
        all_off
            .entry(provider_link(model))
            .and_modify(|all| *all &= marked)
            .or_insert(marked);
    }
    let named = route.and_then(|route| route.skipped.first());
    all_off
        .into_iter()
        .filter_map(|(link, all)| all.then_some(link))
        .chain(named.map(|skipped| provider_link(&skipped.model)))
        .collect()
}

fn provider_link(model: &str) -> String {
    provider_key(ModelRef::parse(model.trim()).provider.as_str())
}

fn runs_on(route: &CallRoute) -> String {
    route.runs_on.as_ref().map_or_else(
        || "No side-call model can run on this machine now.".to_owned(),
        |model| format!("Side calls run on {model}."),
    )
}

fn left_out(skipped: &SkippedModel) -> String {
    let since = skipped.since.map_or_else(String::new, |since| {
        format!(" since {}", since.format(TIME))
    });
    format!(
        "The first model, {}, is left out{since}: {}.",
        skipped.model,
        skipped.reason.trim_end_matches('.')
    )
}

fn allowance_used(window: &FallbackWindow) -> String {
    let next = window.next_call_at.map_or_else(String::new, |at| {
        format!("; the next one is allowed at {}", at.format(TIME))
    });
    format!(
        "The shared allowance of {} fallback calls an hour is used up{next}.",
        window.limit
    )
}

#[cfg(test)]
#[path = "state_fact_tests.rs"]
mod tests;
