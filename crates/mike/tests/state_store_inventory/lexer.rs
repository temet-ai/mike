pub fn code_lines(text: &str) -> Vec<String> {
    let mut lexer = Lexer::default();
    text.split('\n').map(|line| lexer.line(line)).collect()
}

#[derive(Default)]
struct Lexer {
    block: usize,
    raw: Option<usize>,
    string: bool,
}

impl Lexer {
    fn line(&mut self, line: &str) -> String {
        let chars: Vec<char> = line.chars().collect();
        let mut out = String::new();
        let mut at = 0;
        while at < chars.len() {
            at = self.step(&chars, at, &mut out);
        }
        out
    }

    fn step(&mut self, chars: &[char], at: usize, out: &mut String) -> usize {
        if self.block > 0 {
            return self.in_block(chars, at);
        }
        if let Some(hashes) = self.raw {
            return self.in_raw(chars, at, hashes, out);
        }
        if self.string {
            return self.in_string(chars, at, out);
        }
        self.normal(chars, at, out)
    }

    fn in_block(&mut self, chars: &[char], at: usize) -> usize {
        if starts(chars, at, "*/") {
            self.block -= 1;
            return at + 2;
        }
        if starts(chars, at, "/*") {
            self.block += 1;
            return at + 2;
        }
        at + 1
    }

    fn in_raw(&mut self, chars: &[char], at: usize, hashes: usize, out: &mut String) -> usize {
        let closes = chars[at] == '"' && (1..=hashes).all(|k| chars.get(at + k) == Some(&'#'));
        if closes {
            self.raw = None;
            out.push('"');
            return at + 1 + hashes;
        }
        at + 1
    }

    fn in_string(&mut self, chars: &[char], at: usize, out: &mut String) -> usize {
        match chars[at] {
            '\\' => at + 2,
            '"' => {
                self.string = false;
                out.push('"');
                at + 1
            }
            _ => at + 1,
        }
    }

    fn normal(&mut self, chars: &[char], at: usize, out: &mut String) -> usize {
        if starts(chars, at, "//") {
            return chars.len();
        }
        if starts(chars, at, "/*") {
            self.block = 1;
            return at + 2;
        }
        if chars[at] == '"' {
            self.string = true;
            out.push('"');
            return at + 1;
        }
        if let Some((hashes, next)) = raw_start(chars, at) {
            self.raw = Some(hashes);
            out.push('"');
            return next;
        }
        if chars[at] == '\''
            && let Some(next) = char_literal_end(chars, at)
        {
            out.push_str("' '");
            return next;
        }
        out.push(chars[at]);
        at + 1
    }
}

fn starts(chars: &[char], at: usize, pattern: &str) -> bool {
    pattern
        .chars()
        .enumerate()
        .all(|(k, c)| chars.get(at + k) == Some(&c))
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn raw_start(chars: &[char], at: usize) -> Option<(usize, usize)> {
    if chars[at] != 'r' {
        return None;
    }
    let before = at.checked_sub(1).map(|k| chars[k]);
    let byte_prefix = before == Some('b') && (at < 2 || !ident_char(chars[at - 2]));
    if before.is_some_and(ident_char) && !byte_prefix {
        return None;
    }
    let mut next = at + 1;
    while chars.get(next) == Some(&'#') {
        next += 1;
    }
    (chars.get(next) == Some(&'"')).then_some((next - at - 1, next + 1))
}

fn char_literal_end(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at + 1) == Some(&'\\') {
        let close = (at + 3..chars.len()).find(|k| chars[*k] == '\'')?;
        return Some(close + 1);
    }
    (chars.get(at + 2) == Some(&'\'')).then_some(at + 3)
}
