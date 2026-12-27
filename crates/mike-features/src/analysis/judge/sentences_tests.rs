use super::sentences;

#[test]
fn a_sentence_ends_at_its_mark_and_goes_on_over_a_wrapped_line() {
    assert_eq!(
        sentences("It is pushed.\nThe review of 5d6e7f8 is\nstill open. Version 1.2 is out"),
        [
            "it is pushed.",
            "the review of 5d6e7f8 is still open.",
            "version 1.2 is out",
        ]
    );
}

#[test]
fn an_item_is_read_with_the_words_that_lead_to_it() {
    assert_eq!(
        sentences("Fixed.\n\nTo merge next:\n\n- 5d6e7f8 `parser`\n- 1a2b3c4\n\nDone."),
        [
            "fixed.",
            "to merge next:",
            "to merge next: 5d6e7f8 parser",
            "to merge next: 1a2b3c4",
            "done.",
        ]
    );
    assert_eq!(
        sentences("## Not pushed\n1. 5d6e7f8"),
        ["## not pushed", "## not pushed 5d6e7f8"]
    );
}

#[test]
fn pasted_output_and_quotes_are_not_sentences_of_the_answer() {
    assert_eq!(
        sentences("Done.\n```\nmerged 5d6e7f8\n```\n> pushed 5d6e7f8\nBye."),
        ["done.", "bye."]
    );
}
