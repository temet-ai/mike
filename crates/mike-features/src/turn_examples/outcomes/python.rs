use std::sync::LazyLock;

use regex::Regex;

const HARMLESS: &[&str] = &[
    "PIL",
    "argparse",
    "array",
    "ast",
    "base64",
    "bisect",
    "calendar",
    "collections",
    "colorsys",
    "copy",
    "csv",
    "cv2",
    "dataclasses",
    "datetime",
    "decimal",
    "difflib",
    "enum",
    "fontTools",
    "fractions",
    "functools",
    "glob",
    "gzip",
    "hashlib",
    "heapq",
    "html",
    "io",
    "itertools",
    "json",
    "math",
    "matplotlib",
    "numpy",
    "operator",
    "os",
    "pandas",
    "pathlib",
    "pprint",
    "random",
    "re",
    "scipy",
    "shutil",
    "sqlite3",
    "statistics",
    "string",
    "struct",
    "sys",
    "tarfile",
    "tempfile",
    "textwrap",
    "time",
    "tokenize",
    "tomllib",
    "traceback",
    "typing",
    "unicodedata",
    "uuid",
    "warnings",
    "xml",
    "yaml",
    "zipfile",
    "zlib",
];

const MAY_RUN_ANYTHING: &[&str] = &[
    "os.system",
    "os.popen",
    "os.exec",
    "os.spawn",
    "os.posix_spawn",
    "os.fork",
    "os.startfile",
    "from os import",
    "import os as",
    "getattr(os",
    "sys.modules",
    "sys.path",
    "exec(",
    "eval(",
    "$(",
    "`",
];

const FLAGS: &[&str] = &["-B", "-E", "-I", "-S", "-q", "-s", "-u"];

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a Python script {text:?}: {e}"),
    }
}

static IMPORT: LazyLock<Regex> = LazyLock::new(|| pattern(r"\bimport\b|__import__|\bimportlib\b"));
static FROM: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)(?:^|[;:])\s*from[ \t]+([\w.]+)[ \t]+import\b"));
static PLAIN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)(?:^|[;:])\s*import[ \t]+([^;\n#]+)"));
static HEREDOC: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?:^|[^<])<<-?[ \t]*(?:'(\w+)'|"(\w+)"|(\w+))"#));
static INLINE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"(?s)\bpython3?[ \t]+(?:-[A-Za-z]+[ \t]+)*-c[ \t]+(?:'([^']*)'|"((?:[^"\\]|\\.)*)")"#)
});
static FROM_A_PIPE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\|\s*(?:\w+=\S+\s+)*python3?[ \t]*(?:-[ \t]*)?(?:$|[\n;&|)])"));

fn module(name: &str) -> &str {
    let name = name.split_whitespace().next().unwrap_or_default();
    name.split('.').next().unwrap_or_default()
}

fn is_harmless(script: &str) -> bool {
    if MAY_RUN_ANYTHING.iter().any(|word| script.contains(word)) {
        return false;
    }
    let from: Vec<&str> = FROM
        .captures_iter(script)
        .filter_map(|found| found.get(1))
        .map(|name| module(name.as_str()))
        .collect();
    let plain: Vec<&str> = PLAIN
        .captures_iter(script)
        .filter_map(|found| found.get(1))
        .map(|names| names.as_str())
        .collect();
    IMPORT.find_iter(script).count() == from.len() + plain.len()
        && plain
            .iter()
            .flat_map(|names| names.split(',').map(module))
            .chain(from.iter().copied())
            .all(|name| HARMLESS.contains(&name))
}

fn fed_to_python(command: &str) -> Vec<String> {
    let mut scripts = Vec::new();
    let mut lines = command.lines();
    while let Some(line) = lines.next() {
        let ends: Vec<&str> = HEREDOC
            .captures_iter(line)
            .filter_map(|found| (1..=3).find_map(|group| found.get(group)))
            .map(|end| end.as_str())
            .collect();
        for end in ends {
            let body: Vec<&str> = lines
                .by_ref()
                .take_while(|line| line.trim() != end)
                .collect();
            if line.contains("python") {
                scripts.push(body.join("\n"));
            }
        }
    }
    scripts
}

fn typed_in(command: &str) -> Vec<String> {
    INLINE
        .captures_iter(command)
        .filter_map(|found| found.get(1).or_else(|| found.get(2)))
        .map(|script| script.as_str().to_owned())
        .collect()
}

fn names_no_file(words: &[String]) -> bool {
    let mut words = words.iter().skip(1).map(String::as_str);
    words
        .find(|word| *word == "-" || *word == "-c" || !FLAGS.contains(word))
        .is_none_or(|word| word == "-" || word == "-c" || word.starts_with(['>', '2']))
}

pub fn only_computes(command: &str, words: &[String]) -> bool {
    if !names_no_file(words) || FROM_A_PIPE.is_match(command) {
        return false;
    }
    let mut scripts = fed_to_python(command);
    scripts.extend(typed_in(command));
    let runs = command.matches("python").count();
    scripts.len() >= runs && !scripts.is_empty() && scripts.iter().all(|one| is_harmless(one))
}

#[cfg(test)]
#[path = "python_tests.rs"]
mod tests;
