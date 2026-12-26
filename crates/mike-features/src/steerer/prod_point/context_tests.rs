use serde_json::json;

use super::context::{Context, offers_a_choice};
use super::{features, settled_by_the_words, state};

#[test]
fn offers_a_choice_needs_options_and_a_question() {
    for tail in [
        "Shall I use A or B?",
        "Which one?\n1. Keep it\n2. Drop it",
        "- merge now\n- wait\nWhat do you want?",
    ] {
        assert!(offers_a_choice(Some(tail)), "{tail}");
    }
    for tail in [
        "Shall I continue?",
        "1. Did this\n2. Did that",
        "One or two tests fail.",
    ] {
        assert!(!offers_a_choice(Some(tail)), "{tail}");
    }
    assert!(!offers_a_choice(None));
}

#[test]
fn settled_by_the_words_takes_only_a_bare_nudge() {
    let plain = Context::default();
    let done = Some("The first half is done.");
    assert_eq!(settled_by_the_words("continue", done, &plain), Some(true));
    assert_eq!(settled_by_the_words("no don't", done, &plain), None);
    assert_eq!(
        settled_by_the_words("go ahead", Some("Merge it or wait?"), &plain),
        None
    );
}

#[test]
fn settled_by_the_words_a_picture_is_content() {
    let shown = Context {
        has_picture: true,
        ..Context::default()
    };
    assert_eq!(settled_by_the_words("?", None, &shown), Some(false));
}

#[test]
fn features_tell_a_terse_objection_from_a_nudge() {
    let failed = Context {
        checks_failed: 2,
        ..Context::default()
    };
    let objection = features::of(&state("fix that", Some("All done.")), &failed);
    let nudge = features::of(&state("and?", Some("All done.")), &Context::default());
    assert_eq!(objection["objects"], json!(1.0));
    assert_eq!(objection["checks_failed"], json!(1.0));
    assert_eq!(nudge["objects"], json!(0.0));
    assert_eq!(nudge["asks_for_progress"], json!(1.0));
}
