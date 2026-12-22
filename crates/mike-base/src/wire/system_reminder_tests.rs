use std::path::{Path, PathBuf};

use super::*;

#[test]
fn block_puts_the_body_on_its_own_lines_under_the_producers_source() {
    assert_eq!(
        block(Producer::Mail, "hello"),
        "<system-reminder source=\"proxy-mail\">\nhello\n</system-reminder>"
    );
}

#[test]
fn inline_block_adds_no_newlines() {
    assert_eq!(
        inline_block(Producer::Steering, "note"),
        "<system-reminder source=\"proxy-steering\">note</system-reminder>"
    );
}

#[test]
fn producer_sources_are_unique() {
    let sources: Vec<&str> = Producer::ALL.iter().map(|p| p.source()).collect();
    let unique: std::collections::HashSet<&&str> = sources.iter().collect();
    assert_eq!(sources.len(), unique.len());
}

#[test]
fn every_block_reads_back_with_its_producers_source_and_body() {
    for producer in Producer::ALL {
        let text = block(producer, "body");
        let read = whole(&text);
        assert_eq!(
            read.map(|b| b.source),
            Some(Some(producer.source())),
            "{producer:?}"
        );
        assert_eq!(read.map(|b| b.body), Some("\nbody\n"), "{producer:?}");
    }
}

#[test]
fn blocks_reads_bare_and_sourced_blocks_in_order() {
    let text = "a <system-reminder>x</system-reminder> b <system-reminder source=\"proxy-recall\">y</system-reminder> c";
    let found = blocks(text);
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].source, found[0].body), (None, "x"));
    assert_eq!(
        (found[1].source, found[1].body),
        (Some("proxy-recall"), "y")
    );
    assert_eq!(
        &text[found[1].start..found[1].end],
        "<system-reminder source=\"proxy-recall\">y</system-reminder>"
    );
}

#[test]
fn blocks_unclosed_block_runs_to_the_end() {
    let found = blocks("ask <system-reminder>never closed");
    assert_eq!(found.len(), 1);
    assert!(!found[0].closed);
    assert_eq!(found[0].body, "never closed");
}

#[test]
fn open_tag_len_rejects_a_longer_tag_name() {
    assert_eq!(open_tag_len("<system-reminders>x"), None);
    assert_eq!(open_tag_len("<system-reminder>x"), Some(OPEN.len()));
    assert_eq!(
        find_open("<system-reminders> <system-reminder a=\"b\">"),
        Some((19, 23))
    );
}

#[test]
fn without_blocks_drops_an_unclosed_tail_and_without_closed_blocks_keeps_it() {
    let text =
        "keep <system-reminder source=\"proxy-mail\">x</system-reminder> and <system-reminder>tail";
    assert_eq!(without_blocks(text), "keep  and ");
    assert_eq!(
        without_closed_blocks(text),
        "keep  and <system-reminder>tail"
    );
}

#[test]
fn whole_refuses_text_around_the_block() {
    assert!(whole("x <system-reminder>y</system-reminder>").is_none());
    assert!(whole("<system-reminder>y</system-reminder> x").is_none());
}

fn workspace_crates() -> PathBuf {
    crate::store::persistence::test_support::crate_dir()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

fn is_test_segment(segment: &str) -> bool {
    segment == "tests"
        || segment.contains("_tests")
        || segment.starts_with("tests_")
        || segment.starts_with("test_")
        || segment.contains("_test_")
        || segment.ends_with("_test")
}

fn is_test_path(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    is_test_segment(stem)
        || path
            .parent()
            .into_iter()
            .flat_map(Path::components)
            .filter_map(|c| c.as_os_str().to_str())
            .any(is_test_segment)
}

fn production_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            production_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !is_test_path(&path) {
            out.push(path);
        }
    }
}

fn writes_a_tag_by_hand(text: &str) -> Vec<usize> {
    let literal_open = format!("\"{OPEN_PREFIX}");
    text.lines()
        .take_while(|line| line.trim() != "#[cfg(test)]")
        .enumerate()
        .filter(|(_, line)| line.contains(CLOSE_PREFIX) || line.contains(&literal_open))
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn only_this_module_writes_system_reminder_tags() {
    let mut files = Vec::new();
    production_sources(&workspace_crates(), &mut files);
    assert!(files.len() > 100, "the scan found the workspace sources");
    let offenders: Vec<String> = files
        .iter()
        .filter(|p| !p.ends_with("mike-base/src/wire/system_reminder.rs"))
        .flat_map(|p| {
            let text = std::fs::read_to_string(p).unwrap_or_default();
            writes_a_tag_by_hand(&text)
                .into_iter()
                .map(|line| format!("{}:{line}", p.display()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "build system-reminder blocks with wire::system_reminder::block and read them with its constants; these lines write the tag by hand: {offenders:#?}"
    );
}

#[test]
fn the_scan_finds_a_hand_written_block_and_skips_test_modules() {
    let text = "fn a() -> String {\n    format!(\"<system-reminder>\\n{x}\\n</system-reminder>\")\n}\n#[cfg(test)]\nmod tests {\n    const T: &str = \"<system-reminder>t</system-reminder>\";\n}\n";
    assert_eq!(writes_a_tag_by_hand(text), vec![2]);
    assert!(
        writes_a_tag_by_hand("tracing::info!(\"appended <system-reminder> block\");").is_empty()
    );
}

#[test]
fn test_paths_are_skipped_and_production_files_named_like_tests_are_scanned() {
    assert!(is_test_path(Path::new(
        "crates/x/src/steerer/stage/drain_tests/support.rs"
    )));
    assert!(is_test_path(Path::new(
        "crates/x/src/wire/read_dedup_tests_thread.rs"
    )));
    assert!(is_test_path(Path::new("crates/x/tests/e2e/a.rs")));
    assert!(is_test_path(Path::new("crates/x/src/state/test_seams.rs")));
    assert!(!is_test_path(Path::new(
        "crates/x/src/cross_session/backtest.rs"
    )));
    assert!(!is_test_path(Path::new(
        "crates/x/src/reminders/latest_findings.rs"
    )));
}
