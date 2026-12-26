use std::sync::LazyLock;
use std::time::{Duration, Instant};

use chrono::Utc;
use uuid::Uuid;

use crate::bounded_map::BoundedMap;
use crate::lesson_cache::SessionAudience;
use crate::lesson_cache::run_rules::{DeliveryStep, forbidden_by};
use crate::session_state::actors::{self, Inputs, OPERATORS, Policy, SessionView};
use crate::session_state::interjection::stage_key;
use crate::session_state::kind::is_stage_cwd;
use crate::session_state::{Launcher, SessionKind};
use crate::state_store::REQUEST_PRIME_BUDGET;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const RUN_RULES_FOR: Duration = Duration::from_secs(60);
const RUN_RULES_CAP: usize = 1024;

type ReadRules = (Instant, Option<Vec<DeliveryStep>>);
static RUN_RULES: LazyLock<BoundedMap<Uuid, ReadRules>> =
    LazyLock::new(|| BoundedMap::new(RUN_RULES_CAP));

pub static POLICY: Policy = Policy::new("operator_lessons", OPERATORS).uncounted();

pub fn of_view(view: Option<&SessionView>, cwd: Option<&str>) -> SessionAudience {
    let Some(view) = view else {
        return SessionAudience::Unattended;
    };
    let mut view = view.clone();
    let undecided = matches!(view.kind, None | Some(SessionKind::Unknown));
    if undecided && cwd.is_some_and(is_stage_cwd) {
        view.kind = Some(SessionKind::Stage);
    }
    let decision = actors::decide(&view, &POLICY, Inputs::with_cap(i64::MAX), Utc::now());
    let attended = decision.acts();
    match stage_key(view.launcher, &view.launched_for) {
        Some(key) => SessionAudience::Stage { key, attended },
        None if attended => SessionAudience::Operator,
        None => SessionAudience::Unattended,
    }
}

pub enum Seen {
    View(SessionView),
    NotYet,
    Unread,
}

pub fn of_seen(seen: &Seen, cwd: Option<&str>) -> SessionAudience {
    match seen {
        Seen::View(view) => of_view(Some(view), cwd),
        Seen::NotYet => of_view(Some(&SessionView::unknown(0)), cwd),
        Seen::Unread => SessionAudience::Unattended,
    }
}

pub async fn of_session(
    persist: Option<&PersistHandle>,
    session: &str,
    cwd: Option<&str>,
) -> SessionAudience {
    let seen = match persist {
        Some(persist) => tokio::time::timeout(REQUEST_PRIME_BUDGET, seen(persist, session))
            .await
            .unwrap_or(Seen::Unread),
        None => Seen::Unread,
    };
    let audience = in_its_run(persist, session, &seen, of_seen(&seen, cwd)).await;
    tracing::debug!(
        session_id = %session,
        kind = ?match &seen {
            Seen::View(view) => view.kind,
            Seen::NotYet | Seen::Unread => None,
        },
        audience = audience.code(),
        "lesson delivery: the session's audience"
    );
    audience
}

const RUN_BY_A_PROGRAM: [Launcher; 4] = [
    Launcher::MikeFleet,
    Launcher::TemetWork,
    Launcher::MikeJob,
    Launcher::OtherProgram,
];

pub fn of_a_program(session: &str, audience: &SessionAudience) -> bool {
    matches!(audience, SessionAudience::FleetSeat { .. })
        || Uuid::parse_str(session)
            .ok()
            .and_then(actors::calls::cached_by_uuid)
            .and_then(|view| view.launcher)
            .is_some_and(|launcher| RUN_BY_A_PROGRAM.contains(&launcher))
}

pub fn run_by_a_program(session: &str, audience: &SessionAudience) -> bool {
    if matches!(audience, SessionAudience::FleetSeat { .. }) {
        return true;
    }
    Uuid::parse_str(session)
        .ok()
        .and_then(actors::calls::cached_by_uuid)
        .is_some_and(|view| {
            let program = view
                .launcher
                .is_some_and(|launcher| RUN_BY_A_PROGRAM.contains(&launcher));
            program && !crate::judge_worker::supply_verdict::POLICY.leaves_alone(view.kind)
        })
}

pub fn reads_rules_file(session: &str) -> bool {
    Uuid::parse_str(session)
        .ok()
        .and_then(actors::calls::cached_by_uuid)
        .is_none_or(|view| view.kind != Some(SessionKind::Codex))
}

fn may_be_a_seat(seen: &Seen) -> bool {
    match seen {
        Seen::View(view) => {
            is_a_seat(view) || matches!(view.kind, None | Some(SessionKind::Unknown))
        }
        Seen::NotYet | Seen::Unread => true,
    }
}

fn is_a_seat(view: &SessionView) -> bool {
    matches!(
        view.kind,
        Some(SessionKind::FleetSeat | SessionKind::Template)
    )
}

async fn in_its_run(
    persist: Option<&PersistHandle>,
    session: &str,
    seen: &Seen,
    audience: SessionAudience,
) -> SessionAudience {
    let (Some(persist), Ok(uuid)) = (persist, Uuid::parse_str(session)) else {
        return audience;
    };
    if !may_be_a_seat(seen) {
        return audience;
    }
    match forbidden_steps(persist, uuid).await {
        Ok(Some(ruled)) => SessionAudience::FleetSeat { ruled },
        Ok(None) => audience,
        Err(()) if matches!(seen, Seen::View(view) if is_a_seat(view)) => {
            tracing::warn!(session_id = %session, "the rules of this seat's fleet could not be read; lessons that name a delivery step are held back for this prompt");
            SessionAudience::FleetSeat {
                ruled: DeliveryStep::ALL.to_vec(),
            }
        }
        Err(()) => audience,
    }
}

async fn forbidden_steps(
    persist: &PersistHandle,
    session: Uuid,
) -> Result<Option<Vec<DeliveryStep>>, ()> {
    if let Some((read_at, steps)) = RUN_RULES.get(&session)
        && read_at.elapsed() < RUN_RULES_FOR
    {
        return Ok(steps);
    }
    let read = persist.lessons().fleet_rules_of_session(session);
    let Ok(Ok(rules)) = tokio::time::timeout(REQUEST_PRIME_BUDGET, read).await else {
        return Err(());
    };
    let steps = rules.map(|rules| forbidden_by(&rules));
    RUN_RULES.insert(session, (Instant::now(), steps.clone()));
    Ok(steps)
}

async fn seen(persist: &PersistHandle, session: &str) -> Seen {
    let Ok(uuid) = Uuid::parse_str(session) else {
        return Seen::Unread;
    };
    if let Some(view) = actors::calls::cached_by_uuid(uuid) {
        return Seen::View(view);
    }
    match persist.session_row_id(uuid).await {
        Ok(Some(id)) => actors::views_for(persist, &[id])
            .await
            .remove(&id)
            .map_or(Seen::Unread, Seen::View),
        Ok(None) => Seen::NotYet,
        Err(_) => Seen::Unread,
    }
}

#[cfg(test)]
#[path = "audience_tests.rs"]
mod tests;
