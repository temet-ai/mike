#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Field(String),
    Call(String, bool),
    Other,
}

#[derive(Clone, Debug)]
pub struct Chain {
    pub root: String,
    pub root_call: bool,
    pub segs: Vec<Seg>,
}

const WHOLE_CALLS: [&str; 18] = [
    "lock",
    "read",
    "write",
    "get",
    "get_or_init",
    "unwrap",
    "expect",
    "unwrap_or_else",
    "borrow",
    "borrow_mut",
    "as_ref",
    "as_mut",
    "deref",
    "deref_mut",
    "blocking_lock",
    "blocking_read",
    "blocking_write",
    "load",
];

impl Seg {
    pub fn whole(&self) -> bool {
        match self {
            Seg::Field(_) => true,
            Seg::Call(name, args) => {
                WHOLE_CALLS.contains(&name.as_str()) && !(name == "get" && *args)
            }
            Seg::Other => false,
        }
    }
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn parse(text: &str) -> Option<(Chain, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    while at < chars.len() && (chars[at] == '&' || chars[at] == '*' || chars[at].is_whitespace()) {
        at += 1;
    }
    if text[byte(&chars, at)..].starts_with("mut ") {
        at += 4;
    }
    let mut root = ident(&chars, &mut at)?;
    while starts(&chars, at, "::") {
        at += 2;
        if chars.get(at) == Some(&'<') {
            at = balanced(&chars, at)?;
        } else {
            root = ident(&chars, &mut at)?;
        }
    }
    let root_call = chars.get(at) == Some(&'(');
    if root_call {
        at = balanced(&chars, at)?;
    }
    let mut segs = Vec::new();
    while let Some((seg, next)) = segment(&chars, at) {
        segs.push(seg);
        at = next;
    }
    let chain = Chain {
        root,
        root_call,
        segs,
    };
    Some((chain, byte(&chars, at)))
}

fn byte(chars: &[char], at: usize) -> usize {
    chars[..at.min(chars.len())]
        .iter()
        .map(|c| c.len_utf8())
        .sum()
}

fn ident(chars: &[char], at: &mut usize) -> Option<String> {
    let start = *at;
    while *at < chars.len() && ident_char(chars[*at]) {
        *at += 1;
    }
    (*at > start && !chars[start].is_ascii_digit()).then(|| chars[start..*at].iter().collect())
}

fn starts(chars: &[char], at: usize, pattern: &str) -> bool {
    pattern
        .chars()
        .enumerate()
        .all(|(k, c)| chars.get(at + k) == Some(&c))
}

fn balanced(chars: &[char], open_at: usize) -> Option<usize> {
    let open = chars[open_at];
    let close = match open {
        '(' => ')',
        '[' => ']',
        '<' => '>',
        _ => return None,
    };
    let mut depth = 0;
    for (at, c) in chars.iter().enumerate().skip(open_at) {
        if *c == open {
            depth += 1;
        } else if *c == close {
            depth -= 1;
            if depth == 0 {
                return Some(at + 1);
            }
        }
    }
    None
}

fn segment(chars: &[char], start: usize) -> Option<(Seg, usize)> {
    let mut at = start;
    while at < chars.len() && chars[at].is_whitespace() {
        at += 1;
    }
    match chars.get(at)? {
        '?' => Some((Seg::Call("unwrap".to_owned(), false), at + 1)),
        '[' => Some((Seg::Other, balanced(chars, at)?)),
        '.' => member(chars, at + 1),
        _ => None,
    }
}

fn member(chars: &[char], start: usize) -> Option<(Seg, usize)> {
    let mut at = start;
    while at < chars.len() && ident_char(chars[at]) {
        at += 1;
    }
    if at == start {
        return None;
    }
    let name: String = chars[start..at].iter().collect();
    if name == "await" {
        return Some((Seg::Call("unwrap".to_owned(), false), at));
    }
    if starts(chars, at, "::<") {
        at = balanced(chars, at + 2)?;
    }
    if chars.get(at) != Some(&'(') {
        return Some((Seg::Field(name), at));
    }
    let end = balanced(chars, at)?;
    let args = chars[at + 1..end - 1].iter().any(|c| !c.is_whitespace());
    Some((Seg::Call(name, args), end))
}

pub fn receiver_before(text: &str, at: usize) -> String {
    let chars: Vec<char> = text[..at].chars().collect();
    let mut start = chars.len();
    while let Some(next) = step_back(&chars, start) {
        start = next;
    }
    chars[start..].iter().collect()
}

fn step_back(chars: &[char], start: usize) -> Option<usize> {
    let c = *chars.get(start.checked_sub(1)?)?;
    if ident_char(c) || c == '.' || c == '?' {
        return Some(start - 1);
    }
    if let Some(open) = closing(chars, start - 1) {
        return Some(open);
    }
    if c == ':' && start >= 2 && chars[start - 2] == ':' {
        return Some(start - 2);
    }
    if !c.is_whitespace() || chars.get(start) != Some(&'.') {
        return None;
    }
    let back = chars[..start].iter().rposition(|c| !c.is_whitespace())?;
    Some(back + 1)
}

fn closing(chars: &[char], close_at: usize) -> Option<usize> {
    let close = chars[close_at];
    let open = match close {
        ')' => '(',
        ']' => '[',
        '>' if close_at > 0 && chars[close_at - 1] != '-' => '<',
        _ => return None,
    };
    let mut depth = 0;
    for at in (0..=close_at).rev() {
        if chars[at] == close {
            depth += 1;
        } else if chars[at] == open {
            depth -= 1;
            if depth == 0 {
                let generic = open != '<' || (at >= 2 && chars[at - 2..at] == [':', ':']);
                return generic.then_some(at);
            }
        }
    }
    None
}
