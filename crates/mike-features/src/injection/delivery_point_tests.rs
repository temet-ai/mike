use std::path::{Path, PathBuf};

const APPENDER: &str = "append_block_to_last_user_message(";
const ALLOWED: [&str; 2] = [
    "mike-features/src/injection/mod.rs",
    "mike-features/src/reminders/appender.rs",
];

fn is_test_file(path: &Path) -> bool {
    path.components()
        .filter_map(|c| c.as_os_str().to_str())
        .any(|part| part == "tests" || part.contains("_tests") || part.starts_with("test_"))
        || path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.ends_with("tests") || stem.starts_with("test_"))
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                sources(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") && !is_test_file(&path) {
            out.push(path);
        }
    }
}

fn appends_outside_the_gate(text: &str) -> Vec<usize> {
    text.lines()
        .take_while(|line| line.trim() != "#[cfg(test)]")
        .enumerate()
        .filter(|(_, line)| line.contains(APPENDER) && !line.contains("fn append_block"))
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn every_stage_appends_its_block_through_the_injection_delivery_point() {
    let crates = crate::store::persistence::test_support::crate_dir()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut files = Vec::new();
    sources(&crates, &mut files);
    assert!(files.len() > 100, "the scan found the workspace sources");
    let offenders: Vec<String> = files
        .iter()
        .filter(|path| !ALLOWED.iter().any(|allowed| path.ends_with(allowed)))
        .flat_map(|path| {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            appends_outside_the_gate(&text)
                .into_iter()
                .map(|line| format!("{}:{line}", path.display()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "append blocks with crate::injection::append (or reminders::inject::inject_system_reminder), which checks the held-block record and records the block; these lines append directly: {offenders:#?}"
    );
}

#[test]
fn the_scan_finds_a_direct_append_and_skips_test_modules() {
    let text = "fn a() {\n    let b = append_block_to_last_user_message(body, text, id);\n}\n#[cfg(test)]\nmod tests {\n    fn t() { append_block_to_last_user_message(b, t, i); }\n}\n";
    assert_eq!(appends_outside_the_gate(text), vec![2]);
}
