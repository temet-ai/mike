use std::ops::Range;

const FENCE: &str = "```";
const COPIED_TAGS: [&str; 6] = [
    "pasted_content",
    "system-reminder",
    "task-notification",
    "channel",
    "document",
    "quote",
];
const PAIRS: [(char, char); 3] = [('\u{201c}', '\u{201d}'), ('\u{ab}', '\u{bb}'), ('"', '"')];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Place {
    pub code: bool,
    pub quoted: bool,
    pub copied: bool,
}

impl Place {
    pub fn is_the_authors_own_words(self) -> bool {
        !(self.code || self.quoted || self.copied)
    }

    pub fn from_code_name(name: &str) -> Self {
        Self {
            code: name == "code",
            quoted: name == "quoted",
            copied: name == "copied",
        }
    }

    pub fn code_name(self) -> &'static str {
        if self.copied {
            "copied"
        } else if self.code {
            "code"
        } else if self.quoted {
            "quoted"
        } else {
            "own_words"
        }
    }
}

pub fn place_of(text: &str, span: &Range<usize>) -> Place {
    let (Some(before), Some(after)) = (text.get(..span.start), text.get(span.end..)) else {
        return Place::default();
    };
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let line_before = &before[line_start..];
    let line_after = after.split('\n').next().unwrap_or_default();
    Place {
        code: in_a_fence(before) || in_backticks(line_before, line_after),
        quoted: line_before.trim_start().starts_with('>') || in_quotes(line_before, line_after),
        copied: in_a_copied_block(before, after),
    }
}

pub fn place_so_far(before: &str) -> Place {
    let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    Place {
        code: in_a_fence(before) || line.matches('`').count() % 2 == 1,
        quoted: line.trim_start().starts_with('>')
            || PAIRS
                .iter()
                .any(|(open, close)| opened(line, *open, *close)),
        copied: false,
    }
}

pub fn byte_span(text: &str, chars: (usize, usize)) -> Range<usize> {
    let at = |wanted: usize| {
        text.char_indices()
            .nth(wanted)
            .map_or(text.len(), |(byte, _)| byte)
    };
    let start = at(chars.0);
    start..at(chars.1.max(chars.0)).max(start)
}

fn in_a_fence(before: &str) -> bool {
    before
        .lines()
        .filter(|line| line.trim_start().starts_with(FENCE))
        .count()
        % 2
        == 1
}

fn in_backticks(line_before: &str, line_after: &str) -> bool {
    line_before.matches('`').count() % 2 == 1 && line_after.contains('`')
}

fn in_quotes(line_before: &str, line_after: &str) -> bool {
    PAIRS
        .iter()
        .any(|(open, close)| opened(line_before, *open, *close) && line_after.contains(*close))
        || between_single_quotes(line_before, line_after)
}

fn opened(line_before: &str, open: char, close: char) -> bool {
    if open == close {
        return line_before.matches(open).count() % 2 == 1;
    }
    line_before.matches(open).count() > line_before.matches(close).count()
}

fn between_single_quotes(line_before: &str, line_after: &str) -> bool {
    let opens = |c: char| matches!(c, '\'' | '\u{2018}');
    let closes = |c: char| matches!(c, '\'' | '\u{2019}');
    let Some(at) = line_before.rfind(opens) else {
        return false;
    };
    let starts_a_word = line_before[..at]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric());
    let still_open = !line_before[at..].chars().skip(1).any(closes);
    let ends = line_after.char_indices().any(|(i, c)| {
        closes(c)
            && line_after[i + c.len_utf8()..]
                .chars()
                .next()
                .is_none_or(|next| !next.is_alphanumeric())
    });
    starts_a_word && still_open && ends
}

fn in_a_copied_block(before: &str, after: &str) -> bool {
    COPIED_TAGS.iter().any(|tag| {
        let open = format!("<{tag}");
        let close = format!("</{tag}");
        let opens = before.rfind(&open);
        let closed = before.rfind(&close);
        opens.is_some_and(|at| closed.is_none_or(|end| end < at)) && after.contains(&close)
    })
}
