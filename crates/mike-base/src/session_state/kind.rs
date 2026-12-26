#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Interactive,
    Print,
    AskKit,
    FleetSeat,
    Template,
    Workflow,
    Subagent,
    WrightEngineer,
    Codex,
    Agy,
    Stage,
    Unknown,
}

impl SessionKind {
    pub const ALL: [SessionKind; 12] = [
        SessionKind::Interactive,
        SessionKind::Print,
        SessionKind::AskKit,
        SessionKind::FleetSeat,
        SessionKind::Template,
        SessionKind::Workflow,
        SessionKind::Subagent,
        SessionKind::WrightEngineer,
        SessionKind::Codex,
        SessionKind::Agy,
        SessionKind::Stage,
        SessionKind::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SessionKind::Interactive => "interactive",
            SessionKind::Print => "print",
            SessionKind::AskKit => "ask_kit",
            SessionKind::FleetSeat => "fleet_seat",
            SessionKind::Template => "template",
            SessionKind::Workflow => "workflow",
            SessionKind::Subagent => "subagent",
            SessionKind::WrightEngineer => "wright_engineer",
            SessionKind::Codex => "codex",
            SessionKind::Agy => "agy",
            SessionKind::Stage => "stage",
            SessionKind::Unknown => "unknown",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    pub fn class_code(self) -> &'static str {
        match self {
            SessionKind::Interactive | SessionKind::Stage | SessionKind::Unknown => "operator",
            SessionKind::Print
            | SessionKind::AskKit
            | SessionKind::WrightEngineer
            | SessionKind::Codex
            | SessionKind::Agy => "synthetic",
            SessionKind::FleetSeat => "fleet_seat",
            SessionKind::Template => "template",
            SessionKind::Workflow => "workflow",
            SessionKind::Subagent => "subagent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindRule {
    LaunchSeat,
    Wright,
    Codex,
    AskKitCwd,
    StageCwd,
    EntrypointSdk,
    Path,
    Probe,
    JevProbe,
    ProbeRejected,
    Lane,
    LegacyClass,
    LaunchPlain,
    EntrypointCli,
    Flow,
    None,
}

impl KindRule {
    pub const ALL: [KindRule; 16] = [
        KindRule::LaunchSeat,
        KindRule::Wright,
        KindRule::Codex,
        KindRule::AskKitCwd,
        KindRule::StageCwd,
        KindRule::EntrypointSdk,
        KindRule::Path,
        KindRule::Probe,
        KindRule::JevProbe,
        KindRule::ProbeRejected,
        KindRule::Lane,
        KindRule::LegacyClass,
        KindRule::LaunchPlain,
        KindRule::EntrypointCli,
        KindRule::Flow,
        KindRule::None,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            KindRule::LaunchSeat => "launch_seat",
            KindRule::Wright => "wright",
            KindRule::Codex => "codex",
            KindRule::AskKitCwd => "ask_kit_cwd",
            KindRule::StageCwd => "stage_cwd",
            KindRule::EntrypointSdk => "entrypoint_sdk",
            KindRule::Path => "path",
            KindRule::Probe => "probe",
            KindRule::JevProbe => "jev_probe",
            KindRule::ProbeRejected => "probe_rejected",
            KindRule::Lane => "lane",
            KindRule::LegacyClass => "legacy_class",
            KindRule::LaunchPlain => "launch_plain",
            KindRule::EntrypointCli => "entrypoint_cli",
            KindRule::Flow => "flow",
            KindRule::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rule| rule.as_str() == text)
    }

    pub fn rank(self) -> u8 {
        match self {
            KindRule::LaunchSeat => 13,
            KindRule::Wright => 12,
            KindRule::AskKitCwd | KindRule::StageCwd => 10,
            KindRule::EntrypointSdk => 9,
            KindRule::Path => 8,
            KindRule::Probe | KindRule::JevProbe | KindRule::ProbeRejected => 7,
            KindRule::Lane => 6,
            KindRule::LegacyClass => 5,
            KindRule::LaunchPlain => 4,
            KindRule::EntrypointCli => 3,
            KindRule::Codex | KindRule::Flow => 2,
            KindRule::None => 1,
        }
    }

    pub fn supersedes(self, stored: Option<KindRule>) -> bool {
        match stored {
            None => true,
            Some(KindRule::Probe | KindRule::JevProbe) if self == KindRule::ProbeRejected => true,
            Some(old) => self.rank() > old.rank(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchSeat {
    Template,
    FleetSeat,
    Plain,
}

impl LaunchSeat {
    pub fn of(run_id: Option<&str>, seat: Option<&str>) -> Self {
        let seat = seat.unwrap_or_default();
        if seat.starts_with(TEMPLATE_SEAT_PREFIX) {
            LaunchSeat::Template
        } else if run_id.is_some_and(|run| !run.trim().is_empty())
            && !seat.starts_with(COORDINATOR_SEAT_PREFIX)
        {
            LaunchSeat::FleetSeat
        } else {
            LaunchSeat::Plain
        }
    }
}

pub const TEMPLATE_SEAT_PREFIX: &str = "template-";
pub const COORDINATOR_SEAT_PREFIX: &str = "coordinator";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatRole {
    Plain,
    Template,
    Fork,
}

impl SeatRole {
    pub fn as_str(self) -> &'static str {
        match self {
            SeatRole::Plain => "plain",
            SeatRole::Template => "template",
            SeatRole::Fork => "fork",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "plain" => Some(SeatRole::Plain),
            "template" => Some(SeatRole::Template),
            "fork" => Some(SeatRole::Fork),
            _ => None,
        }
    }

    pub fn of(seat: Option<&str>, template_id: Option<i64>) -> Self {
        if seat.is_some_and(|s| s.starts_with(TEMPLATE_SEAT_PREFIX)) {
            SeatRole::Template
        } else if template_id.is_some() {
            SeatRole::Fork
        } else {
            SeatRole::Plain
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entrypoint {
    Sdk,
    AskKit,
    Cli,
}

impl Entrypoint {
    pub fn of(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if raw.is_empty() {
            None
        } else if raw.starts_with("sdk") {
            Some(Entrypoint::Sdk)
        } else if raw.starts_with("ask-kit") {
            Some(Entrypoint::AskKit)
        } else {
            Some(Entrypoint::Cli)
        }
    }

    pub fn is_a_programs(self) -> bool {
        self != Entrypoint::Cli
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeEvidence {
    Matched { verdict: Option<bool> },
    JevYes,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KindEvidence {
    pub launch: Option<LaunchSeat>,
    pub wright: bool,
    pub codex: bool,
    pub cwd: Option<String>,
    pub entrypoint: Option<Entrypoint>,
    pub probe: Option<ProbeEvidence>,
    pub lane: Option<SessionKind>,
    pub flow: bool,
}

pub const ASK_KIT_CWD_SEGMENTS: [&str; 2] = ["/.local/state/ask-kit/", "/warm/cwd"];

pub fn is_ask_kit_cwd(cwd: &str) -> bool {
    ASK_KIT_CWD_SEGMENTS
        .iter()
        .any(|segment| cwd.contains(segment))
}

pub const STAGE_CWD_SEGMENTS: [&str; 2] = ["/.temet/worktrees/", "/.claude/worktrees/readers/"];

const TEMET_WORK_STATE_FOLDERS: [&str; 2] = ["/state/worktrees/", "/state/readers/"];

const ISSUE_FOLDER_PREFIX: &str = "/.claude/worktrees/issue-";

pub fn is_stage_cwd(cwd: &str) -> bool {
    let cwd = format!("{}/", cwd.trim_end_matches('/'));
    STAGE_CWD_SEGMENTS
        .iter()
        .any(|segment| cwd.contains(segment))
        || is_temet_work_state_folder(&cwd)
        || is_issue_folder(&cwd)
}

fn is_temet_work_state_folder(cwd: &str) -> bool {
    TEMET_WORK_STATE_FOLDERS.iter().any(|folder| {
        cwd.match_indices(folder).any(|(at, _)| {
            cwd[..at]
                .rsplit('/')
                .next()
                .is_some_and(|parent| parent.starts_with("temet-work"))
        })
    })
}

fn is_issue_folder(cwd: &str) -> bool {
    cwd.match_indices(ISSUE_FOLDER_PREFIX).any(|(at, _)| {
        let rest = &cwd[at + ISSUE_FOLDER_PREFIX.len()..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && rest[digits..].starts_with('/')
    })
}

pub fn is_claude_scratch(cwd: &str) -> bool {
    let own_folder = |rest: &str| {
        rest.split_once('/')
            .is_some_and(|(uid, _)| !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()))
    };
    ["/tmp/claude-", "/private/tmp/claude-"]
        .iter()
        .filter_map(|lead| cwd.strip_prefix(lead))
        .chain(
            cwd.split_once("/.claude/.cache/tmp/claude-")
                .map(|(_, rest)| rest),
        )
        .any(own_folder)
}

pub fn is_transient_path(cwd: &str) -> bool {
    cwd.starts_with("/tmp/") || cwd.contains("/scratchpad")
}

pub fn classify(evidence: &KindEvidence) -> (SessionKind, KindRule) {
    if let Some(found) = above_probe(evidence) {
        return found;
    }
    match evidence.probe {
        Some(ProbeEvidence::Matched {
            verdict: Some(false),
        }) => (below_probe(evidence).0, KindRule::ProbeRejected),
        Some(ProbeEvidence::Matched { .. }) => (SessionKind::Print, KindRule::Probe),
        Some(ProbeEvidence::JevYes) => (SessionKind::Print, KindRule::JevProbe),
        None => below_probe(evidence),
    }
}

fn above_probe(evidence: &KindEvidence) -> Option<(SessionKind, KindRule)> {
    match evidence.launch {
        Some(LaunchSeat::Template) => return Some((SessionKind::Template, KindRule::LaunchSeat)),
        Some(LaunchSeat::FleetSeat) => {
            return Some((SessionKind::FleetSeat, KindRule::LaunchSeat));
        }
        _ => {}
    }
    if evidence.wright {
        return Some((SessionKind::WrightEngineer, KindRule::Wright));
    }
    let cwd = evidence.cwd.as_deref().unwrap_or_default();
    if is_ask_kit_cwd(cwd) {
        return Some((SessionKind::AskKit, KindRule::AskKitCwd));
    }
    if is_stage_cwd(cwd) {
        return Some((SessionKind::Stage, KindRule::StageCwd));
    }
    match evidence.entrypoint {
        Some(Entrypoint::Sdk) => return Some((SessionKind::Print, KindRule::EntrypointSdk)),
        Some(Entrypoint::AskKit) => return Some((SessionKind::AskKit, KindRule::EntrypointSdk)),
        Some(Entrypoint::Cli) | None => {}
    }
    if is_transient_path(cwd) {
        return Some((SessionKind::Print, KindRule::Path));
    }
    None
}

fn below_probe(evidence: &KindEvidence) -> (SessionKind, KindRule) {
    if let Some(kind) = evidence.lane {
        return (kind, KindRule::Lane);
    }
    if evidence.launch == Some(LaunchSeat::Plain) {
        return (SessionKind::Interactive, KindRule::LaunchPlain);
    }
    if evidence.entrypoint == Some(Entrypoint::Cli) {
        return (SessionKind::Interactive, KindRule::EntrypointCli);
    }
    if evidence.codex {
        return (SessionKind::Codex, KindRule::Codex);
    }
    if evidence.flow {
        return (SessionKind::Interactive, KindRule::Flow);
    }
    (SessionKind::Unknown, KindRule::None)
}

#[cfg(test)]
#[path = "kind_tests.rs"]
mod tests;
