use chrono::{DateTime, Utc};

use super::policy::Policy;
use super::view::SessionView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub feature_on: bool,
    pub can_run: bool,
    pub cap: i64,
}

impl Inputs {
    pub fn with_cap(cap: i64) -> Self {
        Self {
            feature_on: true,
            can_run: true,
            cap,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Skip {
    StateUnavailable,
    FeatureOff,
    MachineCannotRun,
    Kind,
    Ended,
    PastWindow,
    OverCap,
}

impl Skip {
    pub const fn as_str(self) -> &'static str {
        match self {
            Skip::StateUnavailable => "state_unavailable",
            Skip::FeatureOff => "feature_off",
            Skip::MachineCannotRun => "machine_cannot_run",
            Skip::Kind => "kind",
            Skip::Ended => "ended",
            Skip::PastWindow => "past_window",
            Skip::OverCap => "over_cap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Act,
    Skip(Skip),
}

impl Decision {
    pub fn acts(self) -> bool {
        self == Decision::Act
    }

    pub fn skip(self) -> Option<Skip> {
        match self {
            Decision::Act => None,
            Decision::Skip(skip) => Some(skip),
        }
    }
}

pub fn decide(view: &SessionView, policy: &Policy, inputs: Inputs, now: DateTime<Utc>) -> Decision {
    match first_skip(view, policy, inputs, now) {
        Some(skip) => Decision::Skip(skip),
        None => Decision::Act,
    }
}

fn first_skip(
    view: &SessionView,
    policy: &Policy,
    inputs: Inputs,
    now: DateTime<Utc>,
) -> Option<Skip> {
    if !inputs.feature_on {
        return Some(Skip::FeatureOff);
    }
    if !inputs.can_run {
        return Some(Skip::MachineCannotRun);
    }
    if policy.leaves_alone(view.kind) {
        return Some(Skip::Kind);
    }
    if policy.skip_ended && view.ended() {
        return Some(Skip::Ended);
    }
    if past_window(view, policy, now) {
        return Some(Skip::PastWindow);
    }
    if policy.counts && view.calls_24h >= inputs.cap {
        return Some(Skip::OverCap);
    }
    None
}

fn past_window(view: &SessionView, policy: &Policy, now: DateTime<Utc>) -> bool {
    let (Some(window), Some(quiet)) = (policy.window, view.quiet_for(now)) else {
        return false;
    };
    chrono::Duration::from_std(window).is_ok_and(|window| quiet > window)
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
