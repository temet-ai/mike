use std::collections::BTreeSet;
use std::sync::OnceLock;

use regex::{Captures, Regex};

use super::author_trace::pattern;

type Known = OnceLock<Option<Regex>>;

fn any_write() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(
        &KNOWN,
        r#"\.write_(?:text|bytes)\(|writeFile(?:Sync)?\(|appendFile(?:Sync)?\(|open\([^)\n]*,\s*(?:mode\s*=\s*)?['"][rwax+bt]*[wax+]"#,
    )
}

fn known_write() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(
        &KNOWN,
        r#"(?:\bopen\(\s*(?:['"]([^'"\n]+)['"]|(\w+))\s*,\s*(?:mode\s*=\s*)?['"][rwax+bt]*[wax+]|\bPath\(\s*(?:['"]([^'"\n]+)['"]|(\w+))\s*\)\.write_text\(|(?:^|[^\w.)\]])(\w+)\.write_text\(|\bwriteFile(?:Sync)?\(\s*(?:['"]([^'"\n]+)['"]|(\w+))\s*,)"#,
    )
}

fn literal() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(
        &KNOWN,
        r#"(?m)^\s*(?:const |let |var )?(\w+)\s*=\s*(?:(?:pathlib\.)?Path\(\s*)?['"]([^'"\n]+)['"]\s*\)?\s*;?\s*$"#,
    )
}

fn times_set(script: &str, name: &str) -> usize {
    let set = format!(
        r"(?m)(?:^|;)\s*(?:const |let |var )?(?:\w+\s*,\s*)*{name}\s*(?:,\s*\w+\s*)*[-+*/|]?=[^=]|\bfor\s[^\n:]*\b{name}\b[^\n:]*\bin\b|\bas\s+{name}\b|\b{name}\s*:="
    );
    Regex::new(&set).map_or(usize::MAX, |set| set.find_iter(script).count())
}

fn value_of(script: &str, name: &str) -> Option<String> {
    let value = literal()?
        .captures_iter(script)
        .find(|one| one.get(1).is_some_and(|set| set.as_str() == name))?;
    (times_set(script, name) == 1)
        .then(|| value.get(2).map(|value| value.as_str().to_owned()))
        .flatten()
}

fn target_of(script: &str, write: &Captures<'_>) -> Option<String> {
    let text = |at: usize| write.get(at).map(|found| found.as_str());
    if let Some(path) = [1, 3, 6].into_iter().find_map(text) {
        return Some(path.to_owned());
    }
    value_of(script, [2, 4, 5, 7].into_iter().find_map(text)?)
}

pub fn only_target(script: &str) -> Option<String> {
    if script.contains("chdir") {
        return None;
    }
    let targets: Vec<Option<String>> = known_write()?
        .captures_iter(script)
        .map(|write| target_of(script, &write))
        .collect();
    if targets.len() != any_write()?.find_iter(script).count() {
        return None;
    }
    let targets: BTreeSet<String> = targets.into_iter().collect::<Option<_>>()?;
    let mut each = targets.into_iter();
    each.next().filter(|_| each.next().is_none())
}

#[cfg(test)]
#[path = "script_writes_tests.rs"]
mod tests;
