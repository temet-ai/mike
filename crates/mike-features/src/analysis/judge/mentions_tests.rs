use super::{Kind, Mentions};

fn found(text: &str, kind: Kind) -> Vec<String> {
    let mentions = Mentions::of(text);
    mentions.all(kind).map(str::to_owned).collect()
}

#[test]
fn a_change_is_the_same_whichever_way_it_is_written() {
    for text in [
        "see #1152",
        "PR 1152 is open",
        "mike#1152",
        "merge request !1152.",
        "(https://example.com/x/y/pull/1152)",
        "https://example.com/x/y/-/merge_requests/1152/diffs",
    ] {
        assert_eq!(found(text, Kind::Change), ["1152"], "{text}");
    }
}

#[test]
fn a_plain_number_word_or_uuid_is_no_reference() {
    let text = "it took 12345678 steps at the facade, deadbeef, 351aeb6a-143a-4bea-a297-232019f7b465, 127.0.0.1";
    for kind in [Kind::Commit, Kind::Change, Kind::Version] {
        assert!(found(text, kind).is_empty(), "{kind:?}");
    }
}

#[test]
fn a_moved_ref_names_both_commits_and_a_short_id_stands_for_the_long_one() {
    let mentions = Mentions::of("1a2b3c4..5d6e7f8 main -> main");
    let long = "5d6e7f8a9b0c1d2e3f405d6e7f8a9b0c1d2e3f40";
    assert_eq!(mentions.all(Kind::Commit).count(), 2);
    assert!(mentions.has(Kind::Commit, long));
    assert!(!mentions.has(Kind::Commit, "9f8e7d6"));
}

#[test]
fn a_version_has_three_parts_and_its_v_does_not_count() {
    assert_eq!(found("v1.20.3 is out", Kind::Version), ["1.20.3"]);
    assert_eq!(found("1.20.3-alpha.4", Kind::Version), ["1.20.3-alpha.4"]);
    assert!(found("version 1.20", Kind::Version).is_empty());
}

#[test]
fn a_file_is_the_same_with_its_folder_and_line_and_plain_words_are_no_names() {
    let text = "crates/x/src/cues.rs:12 and `with_numbers`, e.g. and/or done.";
    assert_eq!(found(text, Kind::Name), ["cues.rs", "with_numbers"]);
    assert!(Mentions::of("cues.rs").has(Kind::Name, "cues.rs"));
}
