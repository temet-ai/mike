use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::spec::{Alias, Normalize};

const MAX_CONSTANT_DEPTH: usize = 4;
const ROUTE_AREA_DEPTH: usize = 2;

static BRACES: LazyLock<Regex> = LazyLock::new(|| match Regex::new(r"\$?\{[^}]*\}") {
    Ok(re) => re,
    Err(e) => panic!("invalid static placeholder pattern: {e}"),
});

static STRING_CONSTANT: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(r#"\bconst\s+(\w+)\s*(?::[^=\n]*)?=\s*["'`]([^"'`\n]*)["'`]"#) {
        Ok(re) => re,
        Err(e) => panic!("invalid static constant pattern: {e}"),
    }
});

static INTERPOLATED_NAME: LazyLock<Regex> = LazyLock::new(|| match Regex::new(r"\$\{(\w+)\}") {
    Ok(re) => re,
    Err(e) => panic!("invalid static interpolation pattern: {e}"),
});

#[derive(Default)]
pub(super) struct Constants(HashMap<String, String>);

impl Constants {
    pub(super) fn of(source: &str) -> Constants {
        if !source.contains("${") {
            return Constants::default();
        }
        let mut values: HashMap<String, Option<String>> = HashMap::new();
        for found in STRING_CONSTANT.captures_iter(source) {
            let (Some(name), Some(value)) = (found.get(1), found.get(2)) else {
                continue;
            };
            values
                .entry(name.as_str().to_owned())
                .and_modify(|known| {
                    if known.as_deref() != Some(value.as_str()) {
                        *known = None;
                    }
                })
                .or_insert_with(|| Some(value.as_str().to_owned()));
        }
        Constants(
            values
                .into_iter()
                .filter_map(|(name, value)| Some((name, value?)))
                .collect(),
        )
    }

    fn expand<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut expanded = Cow::Borrowed(text);
        for _ in 0..MAX_CONSTANT_DEPTH {
            if self.0.is_empty() || !INTERPOLATED_NAME.is_match(&expanded) {
                break;
            }
            let next = INTERPOLATED_NAME
                .replace_all(&expanded, |found: &Captures<'_>| {
                    match self.0.get(&found[1]) {
                        Some(value) => value.clone(),
                        None => found[0].to_owned(),
                    }
                })
                .into_owned();
            if next == expanded {
                break;
            }
            expanded = Cow::Owned(next);
        }
        expanded
    }
}

pub(super) struct DeclaredName {
    pub(super) name: String,
    pub(super) aliases: Vec<String>,
}

pub(super) fn declared(
    raw: &str,
    normalize: Normalize,
    aliases: &[Alias],
    source: &str,
) -> Option<DeclaredName> {
    let raw = raw.trim();
    let quoted = unquote(raw) != raw;
    let (name, mut extra) = if quoted || !aliases.contains(&Alias::Const) {
        (clean(raw, normalize), Vec::new())
    } else {
        (const_value(raw, source)?, vec![raw.to_owned()])
    };
    if aliases.contains(&Alias::Snake) {
        extra.push(snake(&name));
    }
    Some(DeclaredName {
        name,
        aliases: extra,
    })
}

pub(super) fn clean(raw: &str, normalize: Normalize) -> String {
    let unquoted = unquote(raw.trim());
    match normalize {
        Normalize::Plain => strip_generics(unquoted).to_owned(),
        Normalize::Route => route(unquoted),
    }
}

pub(super) fn prepare_line<'a>(
    line: &'a str,
    normalize: Normalize,
    constants: &Constants,
) -> Cow<'a, str> {
    let expanded = constants.expand(line);
    match normalize {
        Normalize::Route => Cow::Owned(BRACES.replace_all(&expanded, "{}").into_owned()),
        Normalize::Plain => expanded,
    }
}

pub(super) fn same_route_shape(reference: &str, declared: &str) -> bool {
    let called: Vec<&str> = reference.split('/').collect();
    let served: Vec<&str> = declared.split('/').collect();
    called.len() == served.len()
        && called
            .iter()
            .zip(&served)
            .enumerate()
            .all(|(depth, (a, b))| {
                a == b || (depth > ROUTE_AREA_DEPTH && (*a == "{}" || *b == "{}"))
            })
}

pub(super) fn is_comment_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    ["//", "#", "*", "/*", "<!--"]
        .iter()
        .any(|lead| trimmed.starts_with(lead))
}

fn unquote(raw: &str) -> &str {
    for quote in ['"', '\'', '`'] {
        if raw.len() >= 2 && raw.starts_with(quote) && raw.ends_with(quote) {
            return &raw[1..raw.len() - 1];
        }
    }
    raw
}

fn strip_generics(name: &str) -> &str {
    name.split('<').next().unwrap_or(name).trim()
}

fn route(raw: &str) -> String {
    let braced = BRACES.replace_all(raw, "{}");
    let mut trimmed: &str = braced.trim_end_matches(['.', ':', ',']);
    while let Some(rest) = trimmed.strip_suffix("{}") {
        if rest.ends_with('/') {
            break;
        }
        trimmed = rest;
    }
    trimmed.to_owned()
}

fn snake(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn const_value(ident: &str, source: &str) -> Option<String> {
    let pattern = format!(
        r#"const\s+{}\s*:\s*&(?:'static\s+)?str\s*=\s*"([^"]*)""#,
        regex::escape(ident)
    );
    let found = Regex::new(&pattern).ok()?;
    Some(found.captures(source)?.get(1)?.as_str().to_owned())
}
