use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use super::detect::Decls;
use super::report::Report;

const KINDS: [&str; 6] = [
    "handle",
    "cache_of",
    "in_flight",
    "local",
    "display_only",
    "derived",
];
const TABLE_KINDS: [&str; 2] = ["handle", "cache_of"];

static TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z_]+\.(?:[a-z_]+|\*)$").expect("table regex"));
static OWNER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#\d+$").expect("owner regex"));

#[derive(Deserialize)]
pub struct Listing {
    pub store: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub file: String,
    pub name: String,
    pub kind: String,
    pub table: Option<String>,
    pub reason: String,
    pub owner: Option<String>,
    pub clear_ok: Option<Vec<ClearOk>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearOk {
    #[serde(rename = "fn")]
    pub function: String,
    pub reason: String,
}

impl Listing {
    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        toml::from_str(&text).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
    }

    pub fn covering(&self, file: &str, name: &str) -> Option<&Entry> {
        let ty = name.split_once('.').map(|(ty, _)| ty);
        self.store
            .iter()
            .find(|entry| entry.file == file && entry.name == name)
            .or_else(|| {
                self.store
                    .iter()
                    .find(|entry| entry.file == file && Some(entry.name.as_str()) == ty)
            })
    }

    pub fn check(&self, decls: &Decls, report: &mut Report) {
        let mut seen: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for (index, entry) in self.store.iter().enumerate() {
            let at = format!("{} {} (entry {})", entry.file, entry.name, index + 1);
            if let Some(first) = seen.insert((&entry.file, &entry.name), index + 1) {
                report.invalid(format!("{at}: listed twice, first as entry {first}"));
            }
            for problem in entry.problems() {
                report.invalid(format!("{at}: {problem}"));
            }
            if !decls
                .names
                .contains(&(entry.file.clone(), entry.name.clone()))
            {
                report.not_found(format!(
                    "{}: no shipped `static {}`, struct or struct field of that name",
                    entry.file, entry.name
                ));
            }
        }
        for found in &decls.detected {
            if self.covering(&found.file, &found.name).is_none() {
                report.unlisted(format!(
                    "{}:{} {}: {}",
                    found.file, found.line, found.name, found.ty
                ));
            }
        }
    }
}

impl Entry {
    pub fn allows(&self, function: Option<&str>) -> Option<&ClearOk> {
        let function = function?;
        self.clear_ok
            .iter()
            .flatten()
            .find(|allowed| allowed.function == function)
    }

    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if !KINDS.contains(&self.kind.as_str()) {
            problems.push(format!("kind `{}` is not one of {KINDS:?}", self.kind));
        }
        let wants_table = TABLE_KINDS.contains(&self.kind.as_str());
        match &self.table {
            None if wants_table => problems.push(format!("kind `{}` needs a table", self.kind)),
            Some(_) if !wants_table => {
                problems.push(format!("kind `{}` takes no table", self.kind))
            }
            Some(table) if !TABLE.is_match(table) => {
                problems.push(format!("table `{table}` is not schema.table"));
            }
            _ => {}
        }
        if self.reason.trim().is_empty() {
            problems.push("reason is empty".to_owned());
        }
        if let Some(owner) = self.owner.as_ref().filter(|owner| !OWNER.is_match(owner)) {
            problems.push(format!("owner `{owner}` is not #NNN"));
        }
        for allowed in self.clear_ok.iter().flatten() {
            if allowed.function.trim().is_empty() || allowed.reason.trim().is_empty() {
                problems.push("clear_ok needs fn and reason".to_owned());
            }
        }
        if self.clear_ok.as_ref().is_some_and(Vec::is_empty) {
            problems.push("clear_ok is empty".to_owned());
        }
        problems
    }
}
