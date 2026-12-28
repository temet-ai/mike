use super::steps::Step;

const FIRST_MARK: u32 = 0xE000;
const MOST_HELD: usize = 0x1000;
const MOST_DEEP: usize = 16;
const UNREAD: &str = "$(";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inner {
    Command(String),
    Document(char),
    Unread,
}

#[derive(Debug, Default)]
pub struct Held {
    kept: Vec<Vec<Inner>>,
    lost_its_place: bool,
    deep: usize,
}

fn place_of(mark: char) -> Option<usize> {
    let place = u32::from(mark).checked_sub(FIRST_MARK)?;
    usize::try_from(place)
        .ok()
        .filter(|place| *place <= MOST_HELD)
}

fn mark_of(place: usize) -> char {
    u32::try_from(place)
        .ok()
        .and_then(|place| char::from_u32(FIRST_MARK + place))
        .unwrap_or('_')
}

pub fn unread_mark() -> char {
    mark_of(MOST_HELD)
}

fn is_a_mark(ch: char) -> bool {
    place_of(ch).is_some()
}

pub fn without_marks(text: &str, instead: &str) -> String {
    text.replace(is_a_mark, instead)
}

pub fn unread() -> Step {
    Step {
        words: vec![UNREAD.to_owned()],
        ..Step::default()
    }
}

fn after_single_quotes(text: &[char], from: usize) -> Option<usize> {
    let closes = text[from..].iter().position(|ch| *ch == '\'')?;
    Some(from + closes + 1)
}

fn after_double_quotes(text: &[char], from: usize, deep: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at = match *text.get(at)? {
            '"' => return Some(at + 1),
            '`' => return None,
            '\\' => at + 2,
            '$' if text.get(at + 1) == Some(&'(') => closing(text, at + 2, deep)? + 1,
            _ => at + 1,
        };
    }
}

fn closing(text: &[char], from: usize, deep: usize) -> Option<usize> {
    let deep = deep.checked_sub(1)?;
    let mut open = 1_usize;
    let mut at = from;
    loop {
        at = match *text.get(at)? {
            '\\' => at + 2,
            '\'' => after_single_quotes(text, at + 1)?,
            '"' => after_double_quotes(text, at + 1, deep)?,
            '`' => return None,
            ')' if open == 1 => return Some(at),
            ')' => {
                open -= 1;
                at + 1
            }
            '(' => {
                open += 1;
                at + 1
            }
            _ => at + 1,
        };
    }
}

fn closing_backtick(text: &[char], from: usize) -> Option<usize> {
    let ends = text[from..].iter().position(|ch| *ch == '`')?;
    let is_plain = !text[from..from + ends].contains(&'\\');
    is_plain.then_some(from + ends)
}

fn may_end_early(command: &str) -> bool {
    let has_a_comment = command
        .split([' ', '\t', '\n', ';', '(', ')'])
        .any(|word| word.starts_with('#'));
    has_a_comment
        || command
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .any(|word| word == "case")
}

fn is_a_sum(inner: &[char], deep: usize) -> bool {
    inner.first() == Some(&'(') && closing(inner, 1, deep) == Some(inner.len() - 1)
}

impl Held {
    pub fn reserve(&mut self) -> char {
        let place = self.kept.len().min(MOST_HELD);
        if place < MOST_HELD {
            self.kept.push(Vec::new());
        }
        mark_of(place)
    }

    fn fill(&mut self, mark: char, found: Vec<Inner>) {
        if let Some(kept) = place_of(mark).and_then(|place| self.kept.get_mut(place)) {
            *kept = found;
        }
    }

    pub fn fill_with_a_document(&mut self, mark: char, body: &str) {
        let body: Vec<char> = body.chars().collect();
        let found = self.up_to(&body, 0, (None, MOST_DEEP));
        self.fill(mark, found.map(|(found, _)| found).unwrap_or_default());
    }

    pub fn keep_from_quotes(
        &mut self,
        text: &[char],
        from: usize,
    ) -> Option<(Option<char>, usize)> {
        let (found, closes) = self.up_to(text, from, (Some('"'), MOST_DEEP))?;
        let mark = (!found.is_empty()).then(|| {
            let mark = self.reserve();
            self.fill(mark, found);
            mark
        });
        Some((mark, closes))
    }

    pub fn run_within(
        &mut self,
        code: &str,
        split: fn(&str, &mut Self) -> Option<Vec<Step>>,
    ) -> Vec<Step> {
        let places: Vec<usize> = code.chars().filter_map(place_of).collect();
        let mut found = Vec::new();
        self.deep += 1;
        for place in places {
            let Some(kept) = self.kept.get(place).filter(|_| self.deep <= MOST_DEEP) else {
                found.push(unread());
                continue;
            };
            for inner in kept.clone() {
                match inner {
                    Inner::Command(command) => {
                        let read = split(&command, self);
                        found.extend(read.unwrap_or_else(|| vec![unread()]));
                    }
                    Inner::Document(mark) => {
                        found.extend(self.run_within(&mark.to_string(), split));
                    }
                    Inner::Unread => found.push(unread()),
                }
            }
        }
        self.deep -= 1;
        found
    }

    fn read(&mut self, inner: &[char], deep: usize) -> Vec<Inner> {
        if is_a_sum(inner, deep) {
            return self
                .up_to(inner, 0, (None, deep - 1))
                .map(|(found, _)| found)
                .unwrap_or_default();
        }
        let command: String = inner.iter().collect();
        vec![if may_end_early(&command) {
            Inner::Unread
        } else {
            Inner::Command(command)
        }]
    }

    fn up_to(
        &mut self,
        text: &[char],
        from: usize,
        (end, deep): (Option<char>, usize),
    ) -> Option<(Vec<Inner>, usize)> {
        let mut found = Vec::new();
        let mut at = from;
        while let Some(&ch) = text.get(at) {
            if Some(ch) == end {
                return Some((found, at));
            }
            let starts = match ch {
                '`' => at + 1,
                '$' if text.get(at + 1) == Some(&'(') => at + 2,
                _ => {
                    found.extend(is_a_mark(ch).then_some(Inner::Document(ch)));
                    at += if ch == '\\' { 2 } else { 1 };
                    continue;
                }
            };
            let closes = match ch {
                _ if self.lost_its_place => None,
                '`' => closing_backtick(text, starts),
                _ => closing(text, starts, deep),
            };
            if let Some(closes) = closes {
                found.extend(self.read(&text[starts..closes], deep));
                at = closes + 1;
                continue;
            }
            self.lost_its_place = true;
            if found.last() != Some(&Inner::Unread) {
                found.push(Inner::Unread);
            }
            at = starts;
        }
        end.is_none().then_some((found, at))
    }
}

#[cfg(test)]
#[path = "within_tests.rs"]
mod tests;
