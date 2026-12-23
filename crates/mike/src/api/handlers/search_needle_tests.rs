use super::*;

#[test]
fn has_pattern_syntax_needles_written_as_patterns_are_recognised() {
    for needle in [
        r"\.MOV",
        r"2\.5",
        "took [0-9]",
        "first|second",
        "start.*end",
        "[PASS]",
        "a[] then [bc]",
    ] {
        assert!(has_pattern_syntax(needle), "{needle}");
    }
}

#[test]
fn has_pattern_syntax_plain_needles_are_not_recognised() {
    for needle in [
        "touchscreen.tap",
        "2 * 3",
        "list[]",
        "open [ only",
        "close ] only",
        "file.name (copy)",
        "#777",
    ] {
        assert!(!has_pattern_syntax(needle), "{needle}");
    }
}
