use super::*;

fn file(path: &str, line: &str, times: usize) -> String {
    let body = format!("+{line}\n").repeat(times);
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n{body}")
}

#[test]
fn a_patch_is_read_as_one_hunk_per_marker_under_its_file() {
    let patch = format!("{}@@ -9 +9 @@\n-gone\n", file("a.rs", "let x = 1;", 2));
    let found = hunks(&patch);
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].changed, found[1].changed), (2, 1));
    assert!(found.iter().all(|h| h.path == "a.rs"));
    assert!(hunks("no diff at all").is_empty());
}

#[test]
fn every_file_gets_a_part_before_any_file_gets_two() {
    let patch = [
        file("big.rs", "let filler = 1;", 400),
        file("small.rs", "fn needle() {}", 1),
        file("Cargo.lock", "version", 400),
    ]
    .concat();
    let seen = shown(&[patch], &BTreeSet::new(), 1_500);
    assert!(seen.text.contains("--- big.rs") && seen.text.contains("fn needle"));
    assert!(seen.text.chars().count() < 1_700, "{}", seen.text.len());
}

#[test]
fn the_hunk_that_names_what_is_wanted_is_shown_first() {
    let patch = format!(
        "{}@@ -9 +9 @@\n+fn overflow_clause() {{}}\n",
        file("a.rs", "let filler = 1;", 300)
    );
    let seen = shown(&[patch], &words("the overflow_clause is asked"), 400);
    assert!(seen.text.contains("overflow_clause"), "{}", seen.text);
}

#[test]
fn files_without_room_are_named_and_lower_what_is_covered() {
    let patch: String = (0..12)
        .map(|n| file(&format!("f{n:02}.rs"), "let a_long_line_of_code = 1;", 20))
        .collect();
    let seen = shown(&[patch], &BTreeSet::new(), 1_000);
    assert!(!seen.left_out.is_empty());
    assert!(seen.covered < 0.6, "{}", seen.covered);
    let whole = shown(&[file("a.rs", "x", 1)], &BTreeSet::new(), 1_000);
    assert_eq!((whole.left_out.len(), whole.covered), (0, 1.0));
}

#[test]
fn a_generated_file_left_out_does_not_count_as_missing_work() {
    let patch = [file("a.rs", "fn a() {}", 1), file("Cargo.lock", "v", 3)].concat();
    let seen = shown(&[patch], &BTreeSet::new(), 240);
    assert_eq!(seen.left_out, ["Cargo.lock"]);
    assert!((seen.covered - 1.0).abs() < f64::EPSILON);
}
