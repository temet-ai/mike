use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::cfg::item_end;
use super::chain::{Chain, Seg, parse, receiver_before};
use super::tree::SourceFile;

static GUARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\blet\s+(?:(?:Ok|Some)\s*\(\s*)?(?:mut\s+)?([a-z_]\w*)\s*\)?\s*(?::[^=]*)?=\s*")
        .expect("guard regex")
});
static ACCESSOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfn\s+([a-z_]\w*)\s*(?:<[^>]*>)?\s*\(\s*\)").expect("accessor regex")
});
static FUNCTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bfn\s+([A-Za-z_]\w*)").expect("function regex"));
const ACCESSOR_LINES: usize = 6;
const GUARD_LINES: usize = 6;
const EXPAND_DEPTH: usize = 3;

pub enum Store<'a> {
    Static(&'a str),
    Field(&'a str),
    Type(&'a str),
}

impl<'a> Store<'a> {
    pub fn of(name: &'a str) -> Self {
        match name.split_once('.') {
            Some((_, field)) => Store::Field(field),
            None if name.chars().any(|c| c.is_ascii_lowercase()) => Store::Type(name),
            None => Store::Static(name),
        }
    }
}

pub struct Site {
    pub line: usize,
    chains: Vec<Chain>,
}

pub struct FileClears {
    pub sites: Vec<Site>,
    accessors: HashMap<String, String>,
    functions: Vec<(String, usize, usize)>,
}

pub fn file_clears(file: &SourceFile) -> FileClears {
    let guards = guards(file);
    let accessors = accessors(file);
    let sites = (0..file.code.len())
        .filter(|line| file.code[*line].contains(".clear()") && file.shipped(*line))
        .flat_map(|line| sites_on(file, line, &guards))
        .collect();
    FileClears {
        sites,
        accessors,
        functions: functions(file),
    }
}

fn functions(file: &SourceFile) -> Vec<(String, usize, usize)> {
    file.code
        .iter()
        .enumerate()
        .filter_map(|(line, code)| {
            let found = FUNCTION.captures(code)?;
            Some((found[1].to_owned(), line, item_end(&file.code, line)))
        })
        .collect()
}

fn sites_on(file: &SourceFile, line: usize, guards: &HashMap<String, Vec<Chain>>) -> Vec<Site> {
    let mut start = line;
    while start > 0 && continues(&file.code[start]) {
        start -= 1;
    }
    let before: usize = file.code[start..line].iter().map(|l| l.len() + 1).sum();
    let text = file.code[start..=line].join(" ");
    text.match_indices(".clear()")
        .filter(|(at, _)| *at >= before)
        .filter_map(|(at, _)| parse(&receiver_before(&text, at)))
        .map(|(chain, _)| Site {
            line,
            chains: expand(&chain, guards, 0),
        })
        .collect()
}

fn continues(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with('.') || line.starts_with('?')
}

fn guards(file: &SourceFile) -> HashMap<String, Vec<Chain>> {
    let mut guards: HashMap<String, Vec<Chain>> = HashMap::new();
    for (line, code) in file.code.iter().enumerate() {
        if !code.contains("let ") || !file.shipped(line) {
            continue;
        }
        let end = (line + GUARD_LINES).min(file.code.len());
        let text = file.code[line..end].join(" ");
        if let Some((name, chain)) = binding(&text) {
            guards.entry(name).or_default().push(chain);
        }
    }
    guards
}

fn binding(text: &str) -> Option<(String, Chain)> {
    let found = GUARD.captures(text)?;
    let whole = found.get(0).map_or(0, |m| m.end());
    let (chain, used) = parse(&text[whole..])?;
    let rest = text[whole + used..].trim_start();
    let ends = rest.is_empty() || rest.starts_with([';', '{']) || rest.starts_with("else");
    ends.then(|| (found[1].to_owned(), chain))
}

fn accessors(file: &SourceFile) -> HashMap<String, String> {
    let mut accessors = HashMap::new();
    for (line, code) in file.code.iter().enumerate() {
        let Some(found) = ACCESSOR.captures(code).filter(|_| file.shipped(line)) else {
            continue;
        };
        let end = item_end(&file.code, line);
        if end - line <= ACCESSOR_LINES {
            accessors.insert(found[1].to_owned(), file.code[line..=end].join(" "));
        }
    }
    accessors
}

fn expand(chain: &Chain, guards: &HashMap<String, Vec<Chain>>, depth: usize) -> Vec<Chain> {
    let mut out = vec![chain.clone()];
    if chain.root_call || depth >= EXPAND_DEPTH {
        return out;
    }
    for bound in guards.get(&chain.root).into_iter().flatten() {
        for base in expand(bound, guards, depth + 1) {
            let mut segs = base.segs.clone();
            segs.extend(chain.segs.iter().cloned());
            out.push(Chain {
                root: base.root,
                root_call: base.root_call,
                segs,
            });
        }
    }
    out
}

impl FileClears {
    pub fn enclosing(&self, line: usize) -> Option<&str> {
        self.functions
            .iter()
            .filter(|(_, start, end)| (*start..=*end).contains(&line))
            .min_by_key(|(_, start, end)| end - start)
            .map(|(name, _, _)| name.as_str())
    }

    pub fn has_function(&self, name: &str) -> bool {
        self.functions.iter().any(|(found, _, _)| found == name)
    }

    pub fn clears(&self, site: &Site, store: &Store, in_impl: bool) -> bool {
        site.chains
            .iter()
            .any(|chain| self.chain_clears(chain, store, in_impl))
    }

    fn chain_clears(&self, chain: &Chain, store: &Store, in_impl: bool) -> bool {
        match store {
            Store::Static(name) => {
                let rooted = if chain.root_call {
                    self.accessors
                        .get(&chain.root)
                        .is_some_and(|body| mentions(body, name))
                } else {
                    chain.root == *name
                };
                rooted && chain.segs.iter().all(Seg::whole)
            }
            Store::Field(field) => chain
                .segs
                .iter()
                .rposition(|seg| names_field(seg, field))
                .is_some_and(|at| chain.segs[at + 1..].iter().all(Seg::whole)),
            Store::Type(_) => {
                in_impl
                    && chain.root == "self"
                    && !chain.root_call
                    && matches!(
                        chain.segs.first(),
                        Some(Seg::Field(_) | Seg::Call(_, false))
                    )
                    && chain.segs[1..].iter().all(Seg::whole)
            }
        }
    }
}

fn mentions(body: &str, name: &str) -> bool {
    body.match_indices(name).any(|(at, _)| {
        let before = body[..at].chars().next_back();
        let after = body[at + name.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

fn names_field(seg: &Seg, field: &str) -> bool {
    match seg {
        Seg::Field(name) | Seg::Call(name, false) => name == field,
        _ => false,
    }
}
