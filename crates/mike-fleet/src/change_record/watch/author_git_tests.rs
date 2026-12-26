use super::*;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default()
}

fn entry(commit: &str, seconds: i64, action: &str) -> Entry {
    Entry {
        commit: commit.to_owned(),
        at: at(seconds),
        action: action.to_owned(),
    }
}

fn brought(files: &[(&str, Option<&str>)]) -> Brought {
    Brought {
        commit: "c1".to_owned(),
        at: at(100),
        files: files
            .iter()
            .map(|(path, sha)| ((*path).to_owned(), sha.map(str::to_owned)))
            .collect(),
        who: Authorship::Unknown {
            candidates: Vec::new(),
        },
    }
}

#[test]
fn parse_reflog_reads_the_time_of_the_move_and_not_of_the_commit() {
    let raw = "aa\0HEAD@{1766770000}\0merge origin/main: Fast-forward\nbb\0HEAD@{x}\0pull\n";
    assert_eq!(
        parse_reflog(raw),
        [entry(
            "aa",
            1_766_770_000,
            "merge origin/main: Fast-forward"
        )]
    );
}

#[test]
fn recent_leaves_out_commits_and_what_moved_too_early_or_after_the_change() {
    let entries = [
        entry("e", 1_005, "merge origin/main: Fast-forward"),
        entry("d", 1_000, "pull -q: Fast-forward"),
        entry("c", 900, "commit: more"),
        entry("b", 101, "checkout: moving from a to b"),
        entry("a", 99, "merge origin/main: Fast-forward"),
        entry("z", 1, "clone: from somewhere"),
    ];
    let found: Vec<(&str, &str)> = recent(&entries, at(1_001))
        .into_iter()
        .map(|(entry, before)| (entry.commit.as_str(), before.commit.as_str()))
        .collect();
    assert_eq!(found, [("d", "c"), ("b", "a")]);
}

#[test]
fn parse_tree_changes_gives_the_new_version_of_each_file_and_none_for_a_deleted_one() {
    let raw = ":100644 100644 aaa bbb M\0src/a.rs\0:100644 000000 ccc 000 D\0src/b.rs\0";
    let files = parse_tree_changes(raw);
    assert_eq!(files.get("src/a.rs"), Some(&Some("bbb".to_owned())));
    assert_eq!(files.get("src/b.rs"), Some(&None));
    assert_eq!(files.len(), 2);
}

#[test]
fn found_needs_the_exact_version_that_git_wrote() {
    let all = [brought(&[("a.rs", Some("v2")), ("gone.rs", None)])];
    assert!(found(&all, "a.rs", Some("v2")).is_some());
    assert!(found(&all, "gone.rs", None).is_some());
    assert!(found(&all, "a.rs", Some("v3")).is_none());
    assert!(found(&all, "a.rs", None).is_none());
    assert!(found(&all, "other.rs", Some("v2")).is_none());
}
