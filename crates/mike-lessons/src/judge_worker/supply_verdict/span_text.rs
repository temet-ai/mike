use crate::store::persistence::supplied_items::{SpanTurn, TOOL_LINE_BYTES, cut_bytes};
use crate::wire::genuine::PromptAuthor;

pub const TURN_TOOL_BYTES: usize = 3 * 1024;
pub const MAX_MACHINE_TURNS: usize = 20;

pub fn tool_lines(lines: &[String], budget: usize) -> Vec<String> {
    let mut kept = Vec::new();
    let mut used = 0;
    for line in lines {
        let line = cut_bytes(line, TOOL_LINE_BYTES);
        if used + line.len() + 1 > budget {
            break;
        }
        used += line.len() + 1;
        kept.push(line);
    }
    let left = lines.len() - kept.len();
    if left > 0 {
        kept.push(format!("[{left} more calls left out]"));
    }
    kept
}

pub struct Shown<'a> {
    pub number: usize,
    pub turn: &'a SpanTurn,
}

pub fn shown_turns(span: &[SpanTurn], max: usize) -> (Vec<Shown<'_>>, usize) {
    let numbered = span.iter().enumerate().map(|(at, turn)| Shown {
        number: at + 1,
        turn,
    });
    if span.len() <= max || max == 0 {
        return (numbered.collect(), 0);
    }
    let mut kept: Vec<Shown<'_>> = numbered.collect();
    let last = kept.pop();
    kept.truncate(max - 1);
    kept.extend(last);
    (kept, span.len() - max)
}

pub fn machine_turn_name(number: usize, total: usize) -> String {
    format!("machine turn {number} of {total}")
}

pub fn prompt_name(asker: PromptAuthor) -> &'static str {
    if asker == PromptAuthor::Launcher {
        "program's prompt (written by the program that runs this session, not a person)"
    } else {
        "operator prompt"
    }
}

pub fn next_message_name(asker: PromptAuthor, span: &[SpanTurn]) -> String {
    let after = match span.len() {
        0 => "the supplied turn".to_owned(),
        n => machine_turn_name(n, n),
    };
    if asker == PromptAuthor::Launcher {
        format!(
            "program's next prompt, read in place of the operator's next message (after {after})"
        )
    } else {
        format!("operator's next message (after {after})")
    }
}
