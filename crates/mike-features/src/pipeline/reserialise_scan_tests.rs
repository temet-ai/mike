use std::path::{Path, PathBuf};

const REWRITING_FOLDERS: &[&str] = &[
    "lazy_sections",
    "reminder_on_token",
    "reminders",
    "filter",
    "read_dedup",
    "injection",
];

const WHOLE_BODY_CALLS: &[&str] = &[
    "to_vec(&value)",
    "to_vec(&new_body)",
    "to_vec(&body)",
    "to_vec(value)",
];

fn non_test_sources(dir: &Path, out: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            non_test_sources(&path, out)?;
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name.ends_with(".rs") && !name.contains("test") {
            out.push(path);
        }
    }
    Ok(())
}

fn production_part(source: &str) -> &str {
    source
        .find("#[cfg(test)]\nmod tests")
        .map_or(source, |cut| &source[..cut])
}

#[test]
fn no_whole_body_reserialise() -> anyhow::Result<()> {
    let src = crate::store::persistence::test_support::crate_dir().join("src");
    let mut files = Vec::new();
    for folder in REWRITING_FOLDERS {
        non_test_sources(&src.join(folder), &mut files)?;
    }
    anyhow::ensure!(files.len() > 20, "scanned only {} files", files.len());
    let mut offenders = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file)?;
        for (number, line) in production_part(&source).lines().enumerate() {
            if WHOLE_BODY_CALLS.iter().any(|call| line.contains(call)) {
                offenders.push(format!(
                    "{}:{}: {}",
                    file.display(),
                    number + 1,
                    line.trim()
                ));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "a stage re-serialises a whole parsed request; splice it with wire::splice instead:\n{}",
        offenders.join("\n")
    );
    Ok(())
}
