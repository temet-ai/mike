use super::*;

#[test]
fn things_named_are_issue_numbers_and_sessions_however_they_are_written() {
    for text in [
        "look at #249 again",
        "see mike#249.",
        "https://example.org/a/b/issues/249",
        "review PR 249",
    ] {
        assert_eq!(
            things_named(text),
            BTreeSet::from(["#249".to_owned()]),
            "{text}"
        );
    }
    assert!(things_named("fix the 3 colours in 2026").is_empty());
    assert_eq!(
        things_named("check 00000000-0000-4000-8000-000000000123").len(),
        1
    );
}
