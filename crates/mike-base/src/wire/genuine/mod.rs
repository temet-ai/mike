pub mod author;
pub mod disposition;
pub mod envelope;
pub mod markers;
pub mod paste;
pub mod repeat;
pub mod stream;
pub mod templates;
pub mod words;

pub use author::{OpeningLaunch, PromptAuthor, SessionPromptFacts};
pub use words::operator_words;

#[cfg(test)]
pub mod author_tests;
#[cfg(test)]
pub mod disposition_tests;
#[cfg(test)]
pub mod repeat_tests;
#[cfg(test)]
pub mod stream_tests;
#[cfg(test)]
pub mod templates_tests;

pub const CLASSIFIER_VERSION: &str = "genuine-v6";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PromptKind {
    Genuine,
    Empty,
    PeerMessage,
    LoopWakeup,
    ChannelWake,
    TaskNotification,
    BackgroundEvent,
    ToolLoaded,
    HookFeedback,
    Compaction,
    MailboxDelivery,
    SteeringPayload,
    ActivityLabel,
    AnalysisProbe,
    SessionRecap,
    HarnessAuthored,
    AgentLineage,
    ToolPrompt,
    LauncherPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispositionClass {
    Operator,
    Launcher,
    InLaneMachine,
    LaneForeign,
    Probe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureRule {
    A,
    C,
    Envelope,
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveRule {
    A,
    B,
    AB,
    C,
    Envelope,
    Session,
}

pub struct PromptInput<'a> {
    pub text: &'a str,
    pub last_user_message: Option<&'a str>,
    pub author: &'a str,
    pub has_agent_id: bool,
    pub session: SessionPromptFacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptClass {
    pub kind: PromptKind,
    pub rule: Option<CaptureRule>,
    pub author: PromptAuthor,
}

impl PromptClass {
    pub fn new(kind: PromptKind, rule: Option<CaptureRule>) -> Self {
        Self {
            kind,
            rule,
            author: kind.author(),
        }
    }
}

impl PromptKind {
    pub const ALL: [PromptKind; 19] = [
        PromptKind::Genuine,
        PromptKind::Empty,
        PromptKind::PeerMessage,
        PromptKind::LoopWakeup,
        PromptKind::ChannelWake,
        PromptKind::TaskNotification,
        PromptKind::BackgroundEvent,
        PromptKind::ToolLoaded,
        PromptKind::HookFeedback,
        PromptKind::Compaction,
        PromptKind::MailboxDelivery,
        PromptKind::SteeringPayload,
        PromptKind::ActivityLabel,
        PromptKind::AnalysisProbe,
        PromptKind::SessionRecap,
        PromptKind::HarnessAuthored,
        PromptKind::AgentLineage,
        PromptKind::ToolPrompt,
        PromptKind::LauncherPrompt,
    ];

    pub fn stored_code(self) -> &'static str {
        match self {
            PromptKind::Genuine => "operator",
            PromptKind::Empty => "empty-prompt",
            PromptKind::PeerMessage => "teammate-message",
            PromptKind::LoopWakeup => "loop-wakeup",
            PromptKind::ChannelWake => "channel-wake",
            PromptKind::TaskNotification => "task-notification",
            PromptKind::BackgroundEvent => "background-event",
            PromptKind::ToolLoaded => "tool-loaded",
            PromptKind::HookFeedback => "hook-feedback",
            PromptKind::Compaction => "compaction",
            PromptKind::MailboxDelivery => "mailbox-delivery",
            PromptKind::SteeringPayload => "steering-payload",
            PromptKind::ActivityLabel => "activity-label",
            PromptKind::AnalysisProbe => "analysis-probe",
            PromptKind::SessionRecap => "session-recap",
            PromptKind::HarnessAuthored => "harness-authored",
            PromptKind::AgentLineage => "agent-lineage",
            PromptKind::ToolPrompt => "tool-prompt",
            PromptKind::LauncherPrompt => "launcher-prompt",
        }
    }

    pub fn j2_code(self) -> &'static str {
        match self {
            PromptKind::Genuine => "genuine",
            PromptKind::LauncherPrompt => "launcher",
            PromptKind::Empty | PromptKind::MailboxDelivery | PromptKind::SteeringPayload => {
                "empty"
            }
            PromptKind::PeerMessage => "peer-message",
            PromptKind::LoopWakeup | PromptKind::HarnessAuthored | PromptKind::AgentLineage => {
                "loop-wakeup"
            }
            PromptKind::ChannelWake => "channel-wake",
            PromptKind::TaskNotification => "task-notification",
            PromptKind::BackgroundEvent | PromptKind::ToolPrompt => "background-event",
            PromptKind::ToolLoaded => "tool-loaded",
            PromptKind::HookFeedback => "hook-feedback",
            PromptKind::Compaction => "compaction",
            PromptKind::ActivityLabel | PromptKind::AnalysisProbe => "analysis-probe",
            PromptKind::SessionRecap => "session-recap",
        }
    }

    pub fn class(self) -> DispositionClass {
        match self {
            PromptKind::Genuine => DispositionClass::Operator,
            PromptKind::LauncherPrompt => DispositionClass::Launcher,
            PromptKind::ActivityLabel | PromptKind::AnalysisProbe | PromptKind::SessionRecap => {
                DispositionClass::Probe
            }
            PromptKind::AgentLineage => DispositionClass::LaneForeign,
            _ => DispositionClass::InLaneMachine,
        }
    }

    pub fn from_stored_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.stored_code() == code)
    }
}

fn classify_blank(last_user_message: Option<&str>) -> PromptClass {
    let envelope = last_user_message
        .filter(|last| !last.trim().is_empty())
        .and_then(envelope::classify_envelope);
    match envelope {
        Some(kind) => PromptClass::new(kind, Some(CaptureRule::Envelope)),
        None => PromptClass::new(PromptKind::Empty, None),
    }
}

fn classify_text(input: &PromptInput<'_>) -> Option<PromptClass> {
    if let Some(kind) = templates::match_template(input.text) {
        let class = PromptClass::new(kind, Some(CaptureRule::A));
        return Some(if templates::is_plugin_message(input.text) {
            PromptClass {
                author: PromptAuthor::Peer,
                ..class
            }
        } else {
            class
        });
    }
    (input.last_user_message.is_some() && templates::is_task_notification_rewrite(input.text))
        .then(|| PromptClass::new(PromptKind::TaskNotification, Some(CaptureRule::A)))
}

fn classify_lineage(input: &PromptInput<'_>) -> Option<PromptClass> {
    let kind = if input.has_agent_id {
        PromptKind::AgentLineage
    } else if input.author == "harness" {
        PromptKind::HarnessAuthored
    } else {
        return None;
    };
    Some(PromptClass::new(kind, Some(CaptureRule::C)))
}

fn classify_session(input: &PromptInput<'_>) -> PromptClass {
    let typed_meanwhile = input.text.contains(markers::MID_TURN_LEAD_IN);
    if input.session.say_launcher() {
        PromptClass::new(PromptKind::LauncherPrompt, Some(CaptureRule::Session))
    } else if input.session.scheduled && !typed_meanwhile {
        PromptClass::new(PromptKind::LoopWakeup, Some(CaptureRule::Session))
    } else {
        PromptClass::new(PromptKind::Genuine, None)
    }
}

pub fn classify_prompt(input: &PromptInput<'_>) -> PromptClass {
    if input.text.trim().is_empty() {
        return classify_blank(input.last_user_message);
    }
    classify_text(input)
        .or_else(|| classify_lineage(input))
        .unwrap_or_else(|| classify_session(input))
}

pub fn is_genuine_text(text: &str) -> bool {
    classify_prompt(&PromptInput {
        text,
        last_user_message: None,
        author: "operator",
        has_agent_id: false,
        session: SessionPromptFacts::default(),
    })
    .kind
        == PromptKind::Genuine
}

pub fn is_tool_prompt(text: &str) -> bool {
    templates::match_template(text) == Some(PromptKind::ToolPrompt)
}

pub fn opened_by_something_else(opened_by: Option<&str>, prompt: Option<&str>) -> bool {
    opened_by.is_some_and(|by| by != "operator") || prompt.is_some_and(|p| !is_genuine_text(p))
}
