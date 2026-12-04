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
    WorkspaceIdentity,
    WorkspaceProtocol,
}

impl Producer {
    pub const ALL: [Producer; 17] = [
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
        Producer::WorkspaceIdentity,
        Producer::WorkspaceProtocol,
    ];

    pub const fn source(self) -> &'static str {
        match self {
            Producer::AgentLessons => "proxy-agent-lessons",
            Producer::ChangeRecordTail => "proxy-change-record-tail",
            Producer::CodeFindings => "proxy-code-findings",
            Producer::Diagnostics => "proxy-reminders",
            Producer::GitReadHint => "proxy-git-read-hint",
            Producer::HookAnswer => "proxy-hook-answer",
            Producer::LazySection => "proxy-lazy-section",
            Producer::Lessons => "proxy-lessons",
            Producer::Mail => "proxy-mail",
            Producer::MemoryKeeper => "memory-keeper",
            Producer::MemoryNote => "proxy-memory-note",
            Producer::Recall => "proxy-recall",
            Producer::SelfIdentity => "proxy-self-identity",
            Producer::Steering => "proxy-steering",
            Producer::WorkspaceBriefing => "proxy-workspace-briefing",
            Producer::WorkspaceIdentity => "proxy-workspace-identity",
            Producer::WorkspaceProtocol => "proxy-workspace-protocol",
        }
    }

    pub fn open_tag(self) -> String {
        format!("{OPEN_PREFIX} source=\"{}\">", self.source())
    }
}

pub fn block(producer: Producer, body: &str) -> String {
    format!("{}\n{body}\n{CLOSE}", producer.open_tag())
}

pub fn inline_block(producer: Producer, body: &str) -> String {
    format!("{}{body}{CLOSE}", producer.open_tag())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block<'a> {
    pub source: Option<&'a str>,
    pub body: &'a str,
    pub start: usize,
    pub end: usize,
    pub closed: bool,
}

pub fn open_tag_len(text: &str) -> Option<usize> {
    let rest = text.strip_prefix(OPEN_PREFIX)?;
    match rest.chars().next()? {
        '>' => Some(OPEN.len()),
        c if c.is_whitespace() => rest.find('>').map(|at| OPEN_PREFIX.len() + at + 1),
        _ => None,
    }
}

pub fn source_of(open_tag: &str) -> Option<&str> {
    let (_, rest) = open_tag.split_once(" source=\"")?;
    rest.split_once('"').map(|(source, _)| source)
}

pub fn find_open(text: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(rel) = text[from..].find(OPEN_PREFIX) {
        let at = from + rel;
        if let Some(len) = open_tag_len(&text[at..]) {
            return Some((at, len));
        }
        from = at + OPEN_PREFIX.len();
    }
    None
}

pub fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((rel, len)) = find_open(&text[from..]) {
        let start = from + rel;
        let body_start = start + len;
        let source = source_of(&text[start..body_start]);
        let Some(close) = text[body_start..].find(CLOSE) else {
            out.push(Block {
                source,
                body: &text[body_start..],
                start,
                end: text.len(),
                closed: false,
            });
            break;
        };
        let end = body_start + close + CLOSE.len();
        out.push(Block {
            source,
            body: &text[body_start..body_start + close],
            start,
            end,
            closed: true,
        });
        from = end;
    }
    out
}

pub fn whole(text: &str) -> Option<Block<'_>> {
    let len = open_tag_len(text)?;
    let body = text[len..].strip_suffix(CLOSE)?;
    Some(Block {
        source: source_of(&text[..len]),
        body,
        start: 0,
        end: text.len(),
        closed: true,
    })
}

pub fn without_blocks(text: &str) -> String {
    cut(text, blocks(text).iter().map(|b| (b.start, b.end)))
}

pub fn without_closed_blocks(text: &str) -> String {
    cut(
        text,
        blocks(text)
            .iter()
            .filter(|b| b.closed)
            .map(|b| (b.start, b.end)),
    )
}

fn cut(text: &str, spans: impl Iterator<Item = (usize, usize)>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    for (start, end) in spans {
        out.push_str(&text[kept..start]);
        kept = end;
    }
    out.push_str(&text[kept..]);
    out
}

#[cfg(test)]
#[path = "system_reminder_tests.rs"]
mod tests;
