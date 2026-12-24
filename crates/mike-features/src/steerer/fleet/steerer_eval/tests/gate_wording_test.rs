use super::super::*;

#[test]
fn pattern_matches_does_not_match_inside_longer_words() {
    assert!(!pattern_matches(" done", "he abandoned the plan"));
    assert!(!pattern_matches(" complete", "the work is incomplete"));
    assert!(!pattern_matches(" fixed", "the path is unfixed"));
    assert!(!pattern_matches("tests pass", "all contests passed"));
    assert!(!pattern_matches("cat", "the category list"));
}

#[test]
fn pattern_matches_finds_whole_words_and_punctuated_keywords() {
    assert!(pattern_matches(" done", "we are done with it"));
    assert!(pattern_matches("done.", "we are done."));
    assert!(pattern_matches("tests pass", "all tests pass now"));
    assert!(pattern_matches("| cat", "ls | cat"));
    assert!(pattern_matches("cat<<", "cat<<EOF"));
    assert!(pattern_matches("done", "Done"));
}
