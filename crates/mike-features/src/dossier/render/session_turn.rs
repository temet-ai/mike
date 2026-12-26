use super::cut::cut;
use crate::store::persistence::dossier_view::RecordTurnRow;

const SHORT_PROMPT_CAP: usize = 200;
const MACHINE_PROMPT_CAP: usize = 300;
const TOOLS_LISTED: usize = 10;
const COMMAND_CAP: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Full,
    Short,
}

pub struct TurnStyle<'a> {
    pub number: usize,
    pub detail: Detail,
    pub reaction: Option<&'a str>,
}

pub fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_operator(turn: &RecordTurnRow) -> bool {
    match turn.prompt_kind.as_deref() {
        Some(kind) => kind == "genuine",
        None => matches!(turn.opened_by.as_deref(), None | Some("operator")),
    }
}

fn is_a_programs_ask(turn: &RecordTurnRow) -> bool {
    match turn.prompt_kind.as_deref() {
        Some(kind) => kind == "launcher",
        None => turn.opened_by.as_deref() == Some("launcher"),
    }
}

pub fn kind_label(turn: &RecordTurnRow) -> String {
    match turn.prompt_kind.as_deref() {
        Some("genuine") => "operator".to_owned(),
        Some("background-event" | "task-notification") => "background notification".to_owned(),
        Some("loop-wakeup" | "channel-wake") => "wakeup".to_owned(),
        Some("peer-message") => "peer message".to_owned(),
        Some(other) => other.replace('-', " "),
        None => turn
            .opened_by
            .clone()
            .filter(|by| by != "operator")
            .unwrap_or_else(|| "operator".to_owned()),
    }
}

fn prompt_text(turn: &RecordTurnRow, detail: Detail) -> String {
    if is_operator(turn) || is_a_programs_ask(turn) {
        return turn.prompt.clone();
    }
    let cap = match detail {
        Detail::Full => MACHINE_PROMPT_CAP,
        Detail::Short => SHORT_PROMPT_CAP,
    };
    cut(&collapse(&turn.prompt), cap)
}

fn may_have_stopped(turn: &RecordTurnRow) -> bool {
    turn.stop_reason
        .as_deref()
        .is_none_or(|why| ["end_turn", "stop_sequence", "max_tokens", "refusal"].contains(&why))
}

fn stopped_with(turn: &RecordTurnRow) -> String {
    let closing = turn
        .stop_text
        .as_deref()
        .filter(|text| !text.trim().is_empty() && may_have_stopped(turn));
    let body = closing.map_or_else(
        || {
            format!(
                "(no closing reply: stop_reason={}, aborted={}, interrupted={})",
                turn.stop_reason.as_deref().unwrap_or("unknown"),
                turn.aborted.unwrap_or(false),
                turn.interrupted.unwrap_or(false)
            )
        },
        str::to_owned,
    );
    format!("STOPPED WITH:\n{body}")
}

fn checks_part(turn: &RecordTurnRow) -> String {
    match turn.checks_count {
        Some(run) => format!("checks failed {} of {run}", turn.checks_failed.unwrap_or(0)),
        None => "checks not recorded".to_owned(),
    }
}

fn tools_part(turn: &RecordTurnRow) -> String {
    let listed: Vec<String> = turn
        .tools()
        .take(TOOLS_LISTED)
        .map(|(name, n)| format!("{name} x{n}"))
        .collect();
    let more = turn.tool_names.len().saturating_sub(TOOLS_LISTED);
    match (listed.is_empty(), more) {
        (true, _) => "tools none".to_owned(),
        (false, 0) => format!("tools {}", listed.join(" ")),
        (false, more) => format!("tools {} (+{more} more)", listed.join(" ")),
    }
}

fn did_short(turn: &RecordTurnRow) -> String {
    format!(
        "DID: files {}, commits {}, pushes {}, errors {}, {}",
        turn.files_touched,
        turn.commit_count,
        turn.push_count,
        turn.tool_errors,
        checks_part(turn)
    )
}

fn did_full(turn: &RecordTurnRow) -> String {
    let mut out = format!(
        "DID: files {}, commits {}, pushes {}, {}, errors {}, {}, stop_reason={}, ended_on={}, aborted={}, interrupted={}",
        turn.files_touched,
        turn.commit_count,
        turn.push_count,
        tools_part(turn),
        turn.tool_errors,
        checks_part(turn),
        turn.stop_reason.as_deref().unwrap_or("unknown"),
        turn.ended_on.as_deref().unwrap_or("none"),
        turn.aborted.unwrap_or(false),
        turn.interrupted.unwrap_or(false),
    );
    for (label, commands) in [
        ("commit", &turn.commit_commands),
        ("push", &turn.push_commands),
    ] {
        for command in commands {
            out.push_str(&format!(
                "\n  {label}: {}",
                cut(&collapse(command), COMMAND_CAP)
            ));
        }
    }
    out
}

pub fn render_turn(turn: &RecordTurnRow, style: &TurnStyle<'_>) -> String {
    let did = match style.detail {
        Detail::Full => did_full(turn),
        Detail::Short => did_short(turn),
    };
    let mut out = format!(
        "#{} {} {}\nPROMPT:\n{}\n{}\n{did}",
        style.number,
        turn.opened_at.format("%H:%M"),
        kind_label(turn),
        prompt_text(turn, style.detail),
        stopped_with(turn),
    );
    if let Some(reaction) = style.reaction {
        out.push_str(&format!("\nREACTION: {reaction}"));
    }
    out
}
