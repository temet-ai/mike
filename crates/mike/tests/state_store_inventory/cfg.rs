use std::sync::LazyLock;

use regex::Regex;

static MOD_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;").expect("mod regex")
});
static PATH_ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"#\[path\s*=\s*"([^"]+)"\]"#).expect("path regex"));

pub struct TestModule {
    pub name: String,
    pub path: Option<String>,
}

pub struct Masked {
    pub test: Vec<bool>,
    pub modules: Vec<TestModule>,
}

pub fn mask(raw: &[String], code: &[String]) -> Masked {
    let mut test = vec![false; code.len()];
    let mut modules = Vec::new();
    let mut at = 0;
    while at < code.len() {
        if !opens_test_item(&raw[at], &code[at]) {
            at += 1;
            continue;
        }
        let mut item = at + 1;
        let mut path = None;
        while item < code.len() && code[item].trim_start().starts_with("#[") {
            if let Some(found) = PATH_ATTR.captures(&raw[item]) {
                path = Some(found[1].to_owned());
            }
            item += 1;
        }
        let end = item_end(code, item.min(code.len().saturating_sub(1)));
        if let Some(found) = code.get(item).and_then(|line| MOD_DECL.captures(line)) {
            modules.push(TestModule {
                name: found[1].to_owned(),
                path,
            });
        }
        test[at..=end].iter_mut().for_each(|line| *line = true);
        at = end + 1;
    }
    Masked { test, modules }
}

fn opens_test_item(raw: &str, code: &str) -> bool {
    code.trim_start().starts_with("#[cfg(") && test_only(raw.trim())
}

pub fn item_end(code: &[String], start: usize) -> usize {
    let mut braces = 0i32;
    let mut others = 0i32;
    let mut opened = false;
    for (offset, line) in code[start..].iter().enumerate() {
        for c in line.chars() {
            match c {
                '{' => {
                    braces += 1;
                    opened = true;
                }
                '}' => braces -= 1,
                '(' | '[' => others += 1,
                ')' | ']' => others -= 1,
                ';' if !opened && braces == 0 && others == 0 => return start + offset,
                _ => {}
            }
            if opened && braces == 0 {
                return start + offset;
            }
        }
    }
    code.len().saturating_sub(1)
}

fn test_only(attr: &str) -> bool {
    let Some(inner) = attr
        .strip_prefix("#[cfg(")
        .and_then(|rest| rest.strip_suffix(")]"))
    else {
        return false;
    };
    let tokens = tokens(inner);
    let mut at = 0;
    predicate(&tokens, &mut at)
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let literal: String = chars.by_ref().take_while(|c| *c != '"').collect();
            out.push(format!("\"{literal}"));
        } else if c.is_alphanumeric() || c == '_' {
            let mut word = c.to_string();
            while let Some(next) = chars.next_if(|c| c.is_alphanumeric() || *c == '_') {
                word.push(next);
            }
            out.push(word);
        } else if !c.is_whitespace() {
            out.push(c.to_string());
        }
    }
    out
}

fn predicate(tokens: &[String], at: &mut usize) -> bool {
    let Some(word) = tokens.get(*at).cloned() else {
        return false;
    };
    *at += 1;
    match tokens.get(*at).map(String::as_str) {
        Some("(") => {
            *at += 1;
            let arms = arms(tokens, at);
            match word.as_str() {
                "all" => arms.iter().any(|arm| *arm),
                "any" => !arms.is_empty() && arms.iter().all(|arm| *arm),
                _ => false,
            }
        }
        Some("=") => {
            *at += 1;
            let value = tokens.get(*at).cloned().unwrap_or_default();
            *at += 1;
            word == "feature" && value.starts_with("\"test")
        }
        _ => word == "test",
    }
}

fn arms(tokens: &[String], at: &mut usize) -> Vec<bool> {
    let mut arms = Vec::new();
    while let Some(token) = tokens.get(*at) {
        match token.as_str() {
            ")" => {
                *at += 1;
                break;
            }
            "," => *at += 1,
            _ => arms.push(predicate(tokens, at)),
        }
    }
    arms
}
