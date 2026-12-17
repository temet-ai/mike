use super::*;
use crate::mike_state::work::{WorkState, problems_in_words};
use crate::store::persistence::state::actor_work::ActorWork;

pub(crate) const ID: &str = "scoped_work";

pub(crate) fn scoped_work_row(
    work: &WorkState,
    now: chrono::DateTime<chrono::Utc>,
) -> CapabilityRow {
    let (state, detail, fix) = match work.known_at(now) {
        None => (CapabilityState::Active, work.not_known(), ""),
        Some(actors) => standing_of(actors),
    };
    CapabilityRow {
        id: ID,
        label: "Work per session",
        state,
        detail,
        fix: fix.to_owned(),
    }
}

fn standing_of(actors: &[ActorWork]) -> (CapabilityState, String, &'static str) {
    let problems: Vec<String> = actors
        .iter()
        .filter(|actor| !actor.problems.is_empty())
        .map(|actor| format!("{}: {}", actor.actor, problems_in_words(actor).join("; ")))
        .collect();
    if problems.is_empty() {
        let healthy = format!("{} actors, none needs attention", actors.len());
        return (CapabilityState::Active, healthy, "");
    }
    (
        CapabilityState::Degraded,
        problems.join(" | "),
        "Open the row for each actor's figures; its worker record is on /settings/workers",
    )
}

pub(crate) fn with_work(
    mut rows: Vec<super::capabilities::CapabilityOut>,
    work: &WorkState,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<super::capabilities::CapabilityOut> {
    if let Some(row) = rows.iter_mut().find(|out| out.row.id == ID) {
        row.work = work.known_at(now).map(<[ActorWork]>::to_vec);
    }
    rows
}

#[cfg(test)]
#[path = "scoped_work_tests.rs"]
mod tests;
