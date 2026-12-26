use std::str::Chars;

pub enum Part {
    Command(Vec<String>),
    Open,
    Close,
    NextArm,
}

#[derive(Default)]
struct Splitter {
    parts: Vec<Part>,
    words: Vec<String>,
    word: String,
    in_word: bool,
}

impl Splitter {
    fn push(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
    }

    fn end_word(&mut self) {
        if self.in_word {
            self.words.push(std::mem::take(&mut self.word));
            self.in_word = false;
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            let words = std::mem::take(&mut self.words);
            self.parts.push(Part::Command(words));
        }
    }

    fn sign(&mut self, part: Part) {
        self.end_command();
        self.parts.push(part);
    }

    fn semicolon(&mut self, chars: &mut Chars<'_>) {
        if chars.as_str().starts_with([';', '&']) {
            chars.next();
            self.sign(Part::NextArm);
        } else {
            self.end_command();
        }
    }

    fn comment(&mut self, chars: &mut Chars<'_>) {
        chars.find(|c| *c == '\n');
        self.end_command();
    }

    fn quoted(&mut self, chars: &mut Chars<'_>, close: char) {
        self.in_word = true;
        while let Some(c) = chars.next() {
            match c {
                c if c == close => return,
                '\\' if close == '"' => {
                    if let Some(next) = chars.next() {
                        self.push(next);
                    }
                }
                '$' if close == '"' && chars.as_str().starts_with('(') => {
                    self.push(c);
                    self.substitution(chars);
                }
                c => self.push(c),
            }
        }
    }

    fn substitution(&mut self, chars: &mut Chars<'_>) {
        let mut depth = 0_usize;
        while let Some(c) = chars.next() {
            match c {
                '\'' | '"' => self.quoted(chars, c),
                '\\' => self.escaped(chars),
                c => {
                    self.push(c);
                    match c {
                        '(' => depth += 1,
                        ')' => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    if depth == 0 {
                        return;
                    }
                }
            }
        }
    }

    fn escaped(&mut self, chars: &mut Chars<'_>) {
        match chars.next() {
            Some('\n') | None => {}
            Some(next) => self.push(next),
        }
    }
}

pub fn parts(text: &str) -> Vec<Part> {
    let mut split = Splitter::default();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => split.quoted(&mut chars, c),
            '\\' => split.escaped(&mut chars),
            '#' if !split.in_word => split.comment(&mut chars),
            ';' => split.semicolon(&mut chars),
            '&' | '|' | '\n' => split.end_command(),
            '(' => split.sign(Part::Open),
            ')' => split.sign(Part::Close),
            c if c.is_whitespace() => split.end_word(),
            c => split.push(c),
        }
    }
    split.end_command();
    split.parts
}
