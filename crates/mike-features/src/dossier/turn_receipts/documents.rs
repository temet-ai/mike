use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::within::{Held, unread_mark};

static HEREDOC: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(
        r#"(?:^|[^<])<<-?\s*(?:'([A-Za-z_]\w*)'|"([A-Za-z_]\w*)"|\\?([A-Za-z_]\w*)|[^\s<\d=])"#,
    ) {
        Ok(re) => re,
        Err(e) => panic!("invalid heredoc pattern: {e}"),
    }
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    SingleQuotes,
    DoubleQuotes,
    Parentheses,
    Backticks,
    Comment,
}

#[derive(Debug, Default)]
struct Reader {
    places: Vec<Place>,
    before: Option<char>,
    is_escaped: bool,
}

pub fn starts_a_comment(ch: char, before: Option<char>) -> bool {
    ch == '#' && before.is_none_or(|ch| ch.is_whitespace() || ";&|".contains(ch))
}

impl Reader {
    fn reads_commands(&self) -> bool {
        !matches!(
            self.places.last(),
            Some(Place::SingleQuotes | Place::DoubleQuotes | Place::Comment)
        )
    }

    fn passes(&mut self, ch: char) {
        let before = self.before.replace(ch);
        if std::mem::take(&mut self.is_escaped) {
            return;
        }
        let is_quoted = self.places.last() == Some(&Place::DoubleQuotes);
        let enters = match (self.places.last(), ch) {
            (Some(Place::SingleQuotes), '\'')
            | (Some(Place::DoubleQuotes), '"')
            | (Some(Place::Parentheses), ')')
            | (Some(Place::Backticks), '`')
            | (Some(Place::Comment), '\n') => {
                self.places.pop();
                return;
            }
            (Some(Place::SingleQuotes | Place::Comment), _) => return,
            (_, '\\') => {
                self.is_escaped = true;
                return;
            }
            (_, '`') => Place::Backticks,
            (_, '(') if !is_quoted || before == Some('$') => Place::Parentheses,
            (_, '\'') if !is_quoted => Place::SingleQuotes,
            (_, '"') => Place::DoubleQuotes,
            _ if !is_quoted && starts_a_comment(ch, before) => Place::Comment,
            _ => return,
        };
        self.places.push(enters);
    }

    fn reads(&mut self, text: &str) {
        text.chars().for_each(|ch| self.passes(ch));
    }
}

struct Document {
    end: String,
    may_be_indented: bool,
    runs_what_it_holds: Option<char>,
    body: String,
}

impl Document {
    fn opened_by(found: &Captures<'_>, held: &mut Held) -> Option<Self> {
        let name = [1, 2, 3].iter().find_map(|group| found.get(*group))?;
        let is_plain = found.get(3).is_some() && !found[0].contains('\\');
        Some(Self {
            end: name.as_str().to_owned(),
            may_be_indented: found[0].contains("<<-"),
            runs_what_it_holds: is_plain.then(|| held.reserve()),
            body: String::new(),
        })
    }

    fn ends_at(&self, line: &str) -> bool {
        if self.may_be_indented {
            line.trim_start_matches('\t') == self.end
        } else {
            line == self.end
        }
    }
}

fn without_openers(
    line: &str,
    (reader, held): (&mut Reader, &mut Held),
    open: &mut Vec<Document>,
) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut from = 0;
    for found in HEREDOC.captures_iter(line) {
        let Some(whole) = found.get(0) else {
            continue;
        };
        let opens = whole.start() + whole.as_str().find("<<").unwrap_or_default();
        reader.reads(&line[from..opens]);
        kept.push_str(&line[from..opens]);
        from = opens;
        if !reader.reads_commands() {
            continue;
        }
        kept.push(' ');
        if let Some(document) = Document::opened_by(&found, held) {
            kept.extend(document.runs_what_it_holds);
            open.push(document);
            from = whole.end();
        } else {
            kept.push(unread_mark());
            from = opens + "<<".len();
        }
        kept.push(' ');
    }
    reader.reads(&line[from..]);
    reader.reads("\n");
    kept.push_str(&line[from..]);
    kept.push('\n');
    kept
}

pub fn without_documents(command: &str, held: &mut Held) -> Option<String> {
    let mut kept = String::with_capacity(command.len());
    let mut reader = Reader::default();
    let mut open: Vec<Document> = Vec::new();
    for line in command.lines() {
        let Some(document) = open.first_mut() else {
            kept.push_str(&without_openers(line, (&mut reader, &mut *held), &mut open));
            continue;
        };
        if !document.ends_at(line) {
            document.body.push_str(line);
            document.body.push('\n');
            continue;
        }
        let read = open.remove(0);
        if let Some(mark) = read.runs_what_it_holds {
            held.fill_with_a_document(mark, &read.body);
        }
    }
    open.is_empty().then_some(kept)
}

#[cfg(test)]
#[path = "documents_tests.rs"]
mod tests;
