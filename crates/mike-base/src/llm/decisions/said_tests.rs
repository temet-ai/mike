use super::*;

fn read(words: &str) -> Vec<(String, bool)> {
    sentences(words)
        .into_iter()
        .map(|s| (s.text, s.asks))
        .collect()
}

#[test]
fn own_words_leave_out_what_he_pasted_quoted_or_did_not_type() {
    let message = "stop there\n<pasted_content id=\"a1\">you never tested it</pasted_content>\n> you did not push\nthe page says \"you stopped\" again\n```\nreject directive proposal 4\n```\nthanks";
    let own = own_words(message).unwrap_or_default();
    for gone in ["never tested", "did not push", "you stopped", "reject"] {
        assert!(!own.contains(gone), "{gone} is not his own: {own}");
    }
    assert!(own.starts_with("stop there") && own.ends_with("thanks"));
    assert_eq!(own_words("<pasted_content id=\"a1\">never closed"), None);
    assert_eq!(own_words("Mail from mike: you never tested it"), None);
}

#[test]
fn sentences_keep_paths_whole_and_know_a_question() {
    assert_eq!(
        read("You didn't read docs/SCHEMA.md. Why not\ndid you push it\nit is broken?"),
        [
            ("You didn't read docs/SCHEMA.md".to_owned(), false),
            ("Why not".to_owned(), true),
            ("did you push it".to_owned(), true),
            ("it is broken".to_owned(), true),
        ]
    );
    assert_eq!(
        read("do not ask me\ndo it yourself\nhave you tested it"),
        [
            ("do not ask me".to_owned(), false),
            ("do it yourself".to_owned(), false),
            ("have you tested it".to_owned(), true),
        ]
    );
    assert!(read(" ... \n!").is_empty());
}

#[test]
fn a_condition_or_a_guess_is_hedged() {
    assert!(is_hedged("reject 4 if it is still open"));
    assert!(is_hedged("I think you never tested it"));
    assert!(!is_hedged("you never tested it"));
}
