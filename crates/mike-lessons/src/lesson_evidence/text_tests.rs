use super::*;

#[test]
fn details_of_a_rule_are_its_commands_paths_flags_and_numbers() {
    let found = Details::of(
        "Run `scripts/cx  nextest run -p mike`, never plain cargo; logs are in .deploy/mike.log (--keep 30 lines).",
    );
    assert!(found.code.contains("scripts/cx nextest run -p mike"));
    assert!(found.paths.contains(".deploy/mike.log"));
    assert!(found.flags.contains("--keep"));
    assert!(found.numbers.contains("30"));
}

#[test]
fn details_words_with_a_slash_that_are_no_path_are_left_out() {
    assert!(Details::of("Choose and/or decide yes/no").is_empty());
    assert!(Details::of("See https://example.com").is_empty());
}

#[test]
fn details_missing_from_a_shorter_text_are_named() {
    let old = "After a restore, run `vacuum analyze` on port 5440 with --jobs 4.";
    assert_eq!(
        details_missing_from(old, "After a restore, run `vacuum analyze`."),
        ["--jobs", "4", "5440"]
    );
    assert!(details_missing_from(old, old).is_empty());
}

#[test]
fn details_missing_from_does_not_take_part_of_a_longer_number_for_it() {
    assert_eq!(
        details_missing_from("Wait 30 seconds", "Wait 300 seconds"),
        ["30"]
    );
}

#[test]
fn content_words_and_negations_ignore_case_and_filler() {
    assert_eq!(
        content_words("The proxy IS restarted, and the Proxy waits"),
        ["proxy", "restarted", "waits"].map(str::to_owned).into()
    );
    assert_eq!(negations("Never push. Don't wait, do not ask."), 3);
}

#[test]
fn instructions_missing_ignore_numbers_and_the_names_of_placeholders() {
    let old = "Keep it under 1500 tokens and run `temet-work review <issue> approve`.";
    let new = "Keep it under 1800 tokens and run `temet-work review <item> approve`.";
    assert!(instructions_missing_from(old, new).is_empty());
    assert_eq!(
        instructions_missing_from(old, "Keep it under 1800 tokens."),
        ["temet-work review <> approve"]
    );
}

#[test]
fn instructions_missing_names_a_path_and_a_flag() {
    assert_eq!(
        instructions_missing_from(
            "Run it with --locked; the log is .deploy/mike.log.",
            "Run it and read the log."
        ),
        ["--locked", ".deploy/mike.log"]
    );
}
