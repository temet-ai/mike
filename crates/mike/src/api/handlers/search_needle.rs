const LITERAL_NEEDLE_NOTE: &str = "find_text matches the needle as plain text, and this needle has \
     pattern syntax (a backslash, `|`, `.*` or a [class]): nothing was matched as a pattern. Search \
     again for the plain text, one call for each alternative.";

pub(super) fn literal_needle_note(needle: &str) -> Option<String> {
    has_pattern_syntax(needle).then(|| LITERAL_NEEDLE_NOTE.to_owned())
}

fn has_pattern_syntax(needle: &str) -> bool {
    needle.contains(['\\', '|']) || needle.contains(".*") || has_bracket_class(needle)
}

fn has_bracket_class(needle: &str) -> bool {
    needle
        .split('[')
        .skip(1)
        .any(|rest| rest.find(']').is_some_and(|end| end > 0))
}

#[cfg(test)]
#[path = "search_needle_tests.rs"]
mod search_needle_tests;
