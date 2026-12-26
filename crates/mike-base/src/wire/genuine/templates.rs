use std::sync::LazyLock;

use regex::Regex;

use super::PromptKind;
use super::markers::MID_TURN_LEAD_IN;
use super::paste::unwrapped;

fn compile(source: &str) -> Regex {
    match Regex::new(source) {
        Ok(re) => re,
        Err(e) => panic!("invalid static template `{source}`: {e}"),
    }
}

pub const TOOL_PROMPT_PATTERN: &str = r"^\s*(A session-scoped Stop hook is now active with condition:|The [A-Za-z0-9_.-]+ plugin sent a message:|Perform a web search for the query:|You score how well a stand-in predicted|Coordinator wake for fleet )";

const PROGRAM_SOURCES: [(&str, PromptKind); 23] = [
    (r"^\s*<hc[ >]", PromptKind::PeerMessage),
    (
        r"^\s*From session [0-9a-f]{8}(-[0-9a-f-]{27})?: ",
        PromptKind::PeerMessage,
    ),
    (
        r"^\s*Mail from [^\n()]+ \(([^\n()]+, )?session [0-9a-f]{8}(-[0-9a-f-]{27})?\): ",
        PromptKind::PeerMessage,
    ),
    (
        r"^\s*Coordinator( \([^\n()]+\))?: ",
        PromptKind::PeerMessage,
    ),
    (r"^\s*TemeT:", PromptKind::LauncherPrompt),
    (
        r"^\s*(\S+\. )?Your (task )?(brief|handover)( \(\d+ characters\))? is saved at /",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*You are (the|a) Claude (Code )?(implementer (for|responsible for) |session( that other sessions hand work over to\.|\. Another session, with session id ))",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*Round \d+ of \S+ on #\d+: you are step \d+ now\.",
        PromptKind::LauncherPrompt,
    ),
    (r"^\s*temet-work:", PromptKind::LauncherPrompt),
    (
        r"^\s*Fix these, from the review or the checks:",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*The author pushed fixes for \S+; this is review round \d+",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*\S+#\d+ is still waiting on (you|your answer)\b",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*Message \d+ on \S+ from \S+, its \w+",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*Review round \d+ blocked \S+#\d+\.",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*CI failed on the commit pushed to \S+ during its review\.",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*Your session (ended and )?has been started again(\. You are still| so you can answer another agent of)",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*Review the pull request for \S+#\d+: ",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*Round \d+, stage (tend|adopt)\.\s",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*(Work on|Refine) \S+#\d+: [^\n]+ It is issue \d+ of \S+ in its tracker\.",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*GitHub issue \S+/\S+#\d+: [^\n]+\n+\s*https://github\.com/",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*A new round of \S+ on \S*#\d+: you are step \d+ now\.",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*The author pushed \S+ during this review, and its checks passed\b",
        PromptKind::LauncherPrompt,
    ),
    (
        r"^\s*You are (one of the reviewers of this issue\b|this issue's planner[.:]|the arbiter of this issue's review\.|this project's shepherd\.)",
        PromptKind::LauncherPrompt,
    ),
];

const TEMPLATE_SOURCES: [(&str, PromptKind); 26] = [
    (TOOL_PROMPT_PATTERN, PromptKind::ToolPrompt),
    (
        r"^\s*(<system-reminder[^>\n]*>\s*)?Another Claude session sent",
        PromptKind::PeerMessage,
    ),
    (
        r"^\s*<(teammate-message|agent-message)",
        PromptKind::PeerMessage,
    ),
    (
        r"^\s*\[\d+ prior /loop wakeups? found",
        PromptKind::LoopWakeup,
    ),
    (r#"^\s*<channel source="wake""#, PromptKind::ChannelWake),
    (r"^\s*# Autonomous loop check", PromptKind::LoopWakeup),
    (
        r"(?i)^\s*(acceptance|coordinator|observer) seat for fleet [^\n]+ \([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\): (read inbox with get_session_messages|heartbeat)",
        PromptKind::LoopWakeup,
    ),
    (
        r"(?i)(ScheduleWakeup|<<autonomous-loop|re-arm)",
        PromptKind::LoopWakeup,
    ),
    (
        r"(?i)^\s*(fleet|coordinator|coordination|observer|observation|ob1|w-\w+|w\d\w*)\b[^\n]{0,80}\b(cycle|sweep)\b",
        PromptKind::LoopWakeup,
    ),
    (
        r"(?i)^\s*check\s+(your\s+)?(mailbox|inbox)",
        PromptKind::LoopWakeup,
    ),
    (
        r"(?i)^\s*(continue|resume)\s+(as\s+)?(w\d\S*|the\s+fleet\S*|fleet\S*|rt-\S+|#\d+)",
        PromptKind::LoopWakeup,
    ),
    (
        r"(?i)^\s*you\s+are\s+(the\s+)?(w\d\w*|ob\d|observer)\b",
        PromptKind::LoopWakeup,
    ),
    (
        r"(?i)^\s*[a-z]{1,4}\d\w*\s+(fleet\s+)?seat\b",
        PromptKind::LoopWakeup,
    ),
    (r"(?i)^\s*rt-\S+\s+seat", PromptKind::LoopWakeup),
    (r"^\s*<task-notification", PromptKind::TaskNotification),
    (r"^\s*\[SYSTEM NOTIFICATION", PromptKind::BackgroundEvent),
    (
        r"^\s*\[Cross-session idle notice\]",
        PromptKind::BackgroundEvent,
    ),
    (r"^\s*Tool loaded\.\s*\z", PromptKind::ToolLoaded),
    (r"^\s*Stop hook feedback:", PromptKind::HookFeedback),
    (
        r"^\s*This session is being continued from a previous",
        PromptKind::Compaction,
    ),
    (
        r"^\s*(Summarize this portion of a Claude Code session|Analyze this Claude Code session and extract)",
        PromptKind::AnalysisProbe,
    ),
    (
        r"^\s*Describe your most recent action in 3-5 words",
        PromptKind::ActivityLabel,
    ),
    (r"^\s*\[SUGGESTION MODE:", PromptKind::AnalysisProbe),
    (
        r"has the following stopping condition been satisfied",
        PromptKind::AnalysisProbe,
    ),
    (r"^\s*<transcript>", PromptKind::AnalysisProbe),
    (
        r"The user stepped away and is coming back",
        PromptKind::SessionRecap,
    ),
];

type Templates = Vec<(Regex, PromptKind)>;

fn compile_all(sources: &[(&str, PromptKind)]) -> Templates {
    sources
        .iter()
        .map(|(source, kind)| (compile(source), *kind))
        .collect()
}

static PROGRAMS: LazyLock<Templates> = LazyLock::new(|| compile_all(&PROGRAM_SOURCES));

static TEMPLATES: LazyLock<Templates> = LazyLock::new(|| compile_all(&TEMPLATE_SOURCES));

static PLUGIN_MESSAGE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^\s*The [A-Za-z0-9_.-]+ plugin sent a message:"));

static TASK_NOTIFICATION_REWRITE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^\s*Task notification: "));

fn first_match(templates: &Templates, text: &str) -> Option<PromptKind> {
    templates
        .iter()
        .find(|(regex, _)| regex.is_match(text))
        .map(|(_, kind)| *kind)
}

fn typed_by_a_program(text: &str) -> Option<PromptKind> {
    let mut messages = text
        .split(MID_TURN_LEAD_IN)
        .filter(|message| !message.trim().is_empty())
        .map(unwrapped);
    let first = first_match(&PROGRAMS, messages.next()?)?;
    messages
        .all(|message| first_match(&PROGRAMS, message).is_some())
        .then_some(first)
}

pub fn match_template(text: &str) -> Option<PromptKind> {
    typed_by_a_program(text).or_else(|| first_match(&TEMPLATES, text))
}

pub fn is_plugin_message(text: &str) -> bool {
    PLUGIN_MESSAGE.is_match(text)
}

pub fn is_task_notification_rewrite(text: &str) -> bool {
    TASK_NOTIFICATION_REWRITE.is_match(text)
}
