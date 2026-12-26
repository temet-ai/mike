use std::sync::LazyLock;

use regex::Regex;

use crate::dossier::probe_point::{ObservedWork, Settled, settle};
use crate::session_state::kind::{
    KindEvidence, KindRule, LaunchSeat, ProbeEvidence, SessionKind, is_ask_kit_cwd, is_stage_cwd,
    is_transient_path,
};

static PROBE: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(
        r"(?i)Reply with (the single word|exactly|only)|Please greet me|disposable test session|verifying automated steering|^Say (hello|hi)\b",
    ) {
        Ok(re) => re,
        Err(e) => panic!("invalid session class probe pattern: {e}"),
    }
});

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct LaunchFacts {
    pub launch_id: i64,
    pub run_id: Option<String>,
    pub seat: Option<String>,
    pub template_id: Option<i64>,
    pub fork: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LaneSummary {
    pub primary_without_agent_id: i64,
    pub agent_id_requests: i64,
    pub workflow_agent_requests: i64,
}

pub const SHORT_PROMPT_CHARS: usize = 160;

#[derive(Debug, Clone, Default)]
pub struct SessionClassInput {
    pub probe_verdict: Option<bool>,
    pub is_template_session: bool,
    pub launches: Vec<LaunchFacts>,
    pub project_path: Option<String>,
    pub cwd: Option<String>,
    pub flow: bool,
    pub first_prompt: Option<String>,
    pub lanes: LaneSummary,
    pub later_genuine_turn_id: Option<i64>,
    pub work: Option<ObservedWork>,
    pub stored_rule: Option<KindRule>,
}

fn seat_of(launch: &LaunchFacts) -> LaunchSeat {
    LaunchSeat::of(launch.run_id.as_deref(), launch.seat.as_deref())
}

fn launch_evidence(input: &SessionClassInput) -> Option<LaunchSeat> {
    if input.is_template_session {
        return Some(LaunchSeat::Template);
    }
    let seats: Vec<LaunchSeat> = input.launches.iter().map(seat_of).collect();
    [
        LaunchSeat::Template,
        LaunchSeat::FleetSeat,
        LaunchSeat::Plain,
    ]
    .into_iter()
    .find(|wanted| seats.contains(wanted))
}

fn path_of(input: &SessionClassInput) -> Option<&str> {
    input.cwd.as_deref().or(input.project_path.as_deref())
}

pub fn words_of_a_probe(prompt: &str) -> bool {
    PROBE.is_match(prompt.trim_start())
}

fn probe_matches(input: &SessionClassInput) -> bool {
    input.first_prompt.as_deref().is_some_and(words_of_a_probe)
}

pub fn is_held_for_a_probe(input: &SessionClassInput) -> bool {
    matches!(
        input.stored_rule,
        Some(KindRule::Probe | KindRule::JevProbe)
    )
}

fn probe_evidence(input: &SessionClassInput) -> Option<ProbeEvidence> {
    let matched = probe_matches(input);
    let refuted = ProbeEvidence::Matched {
        verdict: Some(false),
    };
    match input.work.as_ref().and_then(settle) {
        Some(Settled::RealWork) => {
            return (matched || is_held_for_a_probe(input)).then_some(refuted);
        }
        Some(Settled::DeclaredTest) if matched => {
            return Some(ProbeEvidence::Matched {
                verdict: Some(true),
            });
        }
        Some(Settled::DeclaredTest) => return Some(ProbeEvidence::JevYes),
        None => {}
    }
    match (matched, input.probe_verdict) {
        (true, verdict) => Some(ProbeEvidence::Matched { verdict }),
        (false, Some(true)) => Some(ProbeEvidence::JevYes),
        (false, _) => None,
    }
}

fn lane_kind(lanes: &LaneSummary) -> Option<SessionKind> {
    if lanes.primary_without_agent_id > 0 || lanes.agent_id_requests == 0 {
        return None;
    }
    if lanes.workflow_agent_requests == lanes.agent_id_requests {
        Some(SessionKind::Workflow)
    } else {
        Some(SessionKind::Subagent)
    }
}

pub fn kind_evidence(input: &SessionClassInput) -> KindEvidence {
    KindEvidence {
        launch: launch_evidence(input),
        cwd: path_of(input).map(str::to_owned),
        probe: probe_evidence(input),
        lane: lane_kind(&input.lanes),
        flow: input.flow,
        ..KindEvidence::default()
    }
}

pub fn probe_candidate(input: &SessionClassInput) -> Option<crate::dossier::probe_point::Reason> {
    use crate::dossier::probe_point::Reason;
    let prompt = input.first_prompt.as_deref()?.trim_start();
    let seat_or_template = matches!(
        launch_evidence(input),
        Some(LaunchSeat::Template | LaunchSeat::FleetSeat)
    );
    let folder_settles_it = path_of(input)
        .is_some_and(|path| is_transient_path(path) || is_ask_kit_cwd(path) || is_stage_cwd(path));
    if seat_or_template || folder_settles_it || input.lanes.primary_without_agent_id == 0 {
        return None;
    }
    if PROBE.is_match(prompt) {
        return Some(Reason::RegexMatch);
    }
    (input.later_genuine_turn_id.is_none() && prompt.chars().count() <= SHORT_PROMPT_CHARS)
        .then_some(Reason::ShortSingleTurn)
}
