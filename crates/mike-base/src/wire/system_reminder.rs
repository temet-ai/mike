pub const TAG: &str = "system-reminder";
pub const OPEN_PREFIX: &str = "<system-reminder";
pub const OPEN: &str = "<system-reminder>";
pub const CLOSE: &str = "</system-reminder>";
pub const CLOSE_PREFIX: &str = "</system-reminder";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Producer {
    AgentLessons,
    ChangeRecordTail,
    CodeFindings,
    Diagnostics,
    GitReadHint,
    HookAnswer,
    LazySection,
    Lessons,
    Mail,
    MemoryKeeper,
    MemoryNote,
    Recall,
    SelfIdentity,
    Steering,
    WorkspaceBriefing,
    WorkspaceProtocol,
}

impl Producer {
    pub const ALL: [Producer; 16] = [
        Producer::AgentLessons,
        Producer::ChangeRecordTail,
        Producer::CodeFindings,
        Producer::Diagnostics,
        Producer::GitReadHint,
        Producer::HookAnswer,
        Producer::LazySection,
        Producer::Lessons,
        Producer::Mail,
        Producer::MemoryKeeper,
        Producer::MemoryNote,
        Producer::Recall,
        Producer::SelfIdentity,
        Producer::Steering,
        Producer::WorkspaceBriefing,
        Producer::WorkspaceProtocol,
    ];

    pub const fn source(self) -> Option<&'static str> {
        match self {
            Producer::AgentLessons => Some("proxy-agent-lessons"),
            Producer::Diagnostics => Some("proxy-reminders"),
            Producer::Lessons => Some("proxy-lessons"),
            Producer::MemoryKeeper => Some("memory-keeper"),
            Producer::SelfIdentity => Some("proxy-self-identity"),
            Producer::WorkspaceBriefing => Some("proxy-workspace-briefing"),
            Producer::WorkspaceProtocol => Some("proxy-workspace-protocol"),
            Producer::ChangeRecordTail
            | Producer::CodeFindings
            | Producer::GitReadHint
            | Producer::HookAnswer
            | Producer::LazySection
            | Producer::Mail
            | Producer::MemoryNote
            | Producer::Recall
            | Producer::Steering => None,
        }
    }

    pub fn open_tag(self) -> String {
        match self.source() {
            Some(source) => format!("{OPEN_PREFIX} source=\"{source}\">"),
            None => OPEN.to_owned(),
        }
    }
}

pub fn block(producer: Producer, body: &str) -> String {
    format!("{}\n{body}\n{CLOSE}", producer.open_tag())
}

pub fn inline_block(producer: Producer, body: &str) -> String {
    format!("{}{body}{CLOSE}", producer.open_tag())
}

#[cfg(test)]
#[path = "system_reminder_tests.rs"]
mod tests;
