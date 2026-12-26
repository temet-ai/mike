use super::place::{Place, byte_span, place_of, place_so_far};

fn place(text: &str, phrase: &str) -> Place {
    let at = text.find(phrase).unwrap_or_default();
    place_of(text, &(at..at + phrase.len()))
}

#[test]
fn place_of_plain_words_is_the_authors_own() {
    for text in [
        "You can push now.",
        "That's fine, you can push it, it's done.",
        "```\nls\n```\nyou can push",
        "She said \"no\" but you can push",
    ] {
        assert!(place(text, "can push").is_the_authors_own_words(), "{text}");
    }
}

#[test]
fn place_of_quotes_is_quoted() {
    for text in [
        "He wrote \"you can push\" in the ticket",
        "The rule says \u{201c}you can push\u{201d} there",
        "The label 'you can push' is wrong",
        "> you can push\nis what it said",
    ] {
        assert!(place(text, "can push").quoted, "{text}");
    }
}

#[test]
fn place_of_code_is_code() {
    for text in [
        "Run `you can push` there",
        "```sh\necho you can push\n```",
        "text\n  ```\nyou can push\n```\nmore",
    ] {
        assert!(place(text, "can push").code, "{text}");
    }
}

#[test]
fn place_of_a_pasted_block_is_copied_only_inside_it() {
    let text = "Look: <pasted_content id=\"1\">then push it</pasted_content> and then push this";
    assert!(place(text, "then push it").copied);
    assert!(!place(text, "then push this").copied);
    let unclosed = "<channel> then push it";
    assert!(!place(unclosed, "then push it").copied);
}

#[test]
fn place_of_a_span_off_a_character_boundary_is_empty() {
    assert_eq!(place_of("é", &(1..1)), Place::default());
    assert_eq!(place_of("abc", &(2..9)), Place::default());
}

#[test]
fn byte_span_follows_characters() {
    assert_eq!(byte_span("éa push", (3, 7)), 4..8);
    assert_eq!(byte_span("ab", (5, 9)), 2..2);
}

#[test]
fn place_so_far_reads_only_what_was_written_before() {
    assert!(place_so_far("The label is \"").quoted);
    assert!(place_so_far("Run `").code);
    assert!(place_so_far("```\n").code);
    assert!(place_so_far("He said \"no\". It is ").is_the_authors_own_words());
    assert!(place_so_far("").is_the_authors_own_words());
}
