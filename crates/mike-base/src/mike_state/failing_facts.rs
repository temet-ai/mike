use chrono::{DateTime, Utc};

use super::alerts::fact;
use super::cache::{FailingNow, not_known_since};
use super::local::Fact;
use crate::store::persistence::state::repeated_failures::{
    FailingKind, FailingPass, RepeatedFailure,
};
use crate::web_base::capability::CapabilityState;

pub(super) fn failing_facts(failing: &FailingNow, now: DateTime<Utc>) -> Vec<Fact> {
    let Some(rows) = failing.known_at(now) else {
        return vec![Fact {
            known: false,
            detail: not_known_since("What keeps failing is", failing.read_at),
            ..fact(
                "repeated_failures",
                "Repeated failures",
                CapabilityState::Active,
                now,
            )
        }];
    };
    rows.iter().map(|row| failing_fact(row, now)).collect()
}

fn failing_fact(row: &RepeatedFailure, now: DateTime<Utc>) -> Fact {
    let (id, label) = match row.kind {
        FailingKind::Job => ("job_failing", "Job keeps failing"),
        FailingKind::Worker => ("worker_failing", "Worker keeps failing"),
    };
    Fact {
        detail: in_words(row),
        fix: "Every reason and the latest report are on the Machines page".to_owned(),
        href: Some(format!("/machines#{}", row.anchor)),
        ..fact(id, label, CapabilityState::Degraded, now)
    }
}

fn in_words(row: &RepeatedFailure) -> String {
    let counts: Vec<String> = row.passes.iter().filter_map(pass_in_words).collect();
    format!(
        "{} {} on {} has failed the same way {}.{}",
        match row.kind {
            FailingKind::Job => "Job",
            FailingKind::Worker => "Worker",
        },
        row.name,
        row.machine_name.as_deref().unwrap_or("an unknown machine"),
        counts.join(", and "),
        reason_in_words(row),
    )
}

fn pass_in_words(pass: &FailingPass) -> Option<String> {
    let most = pass.reasons.first()?;
    let kind = pass.pass.map_or_else(String::new, |kind| {
        format!(" in its {} passes", kind.as_str())
    });
    Some(format!(
        "{} times in a row since {}{kind}",
        most.times,
        most.since.format("%Y-%m-%d %H:%M UTC")
    ))
}

fn reason_in_words(row: &RepeatedFailure) -> String {
    let mut reasons = row.passes.iter().flat_map(|pass| &pass.reasons);
    let Some(first) = reasons.next().map(|repeated| &repeated.reason) else {
        return String::new();
    };
    let ended = if first.ended.is_empty() {
        "The reason".to_owned()
    } else {
        format!("It ended with {}", first.ended)
    };
    let more = match reasons.count() {
        0 => String::new(),
        1 => " (and 1 more reason)".to_owned(),
        more => format!(" (and {more} more reasons)"),
    };
    format!(" {ended}: {}{more}", first.text)
}
