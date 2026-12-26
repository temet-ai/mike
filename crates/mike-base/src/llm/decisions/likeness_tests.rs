use serde_json::json;

use super::*;

#[test]
fn words_drop_short_and_common_words_and_read_a_plural_as_its_singular() {
    assert_eq!(
        Words::of("The lessons, about a lesson: fix it with UI"),
        Words::of("lesson fix")
    );
    assert_eq!(Words::of("status class").len(), 2);
    assert!(Words::of("status").shared(&Words::of("statu")) == 0);
}

#[test]
fn a_rare_shared_word_counts_for_more_than_one_every_option_holds() {
    let options = [
        Words::of("mike proxy deploy"),
        Words::of("mike proxy lesson"),
        Words::of("mike proxy search"),
    ];
    let rarity = Rarity::among(&options);
    let asked = Words::of("mike deploy");
    assert!(rarity.share(&asked, &options[0]) > 0.99);
    assert!(rarity.share(&asked, &options[1]) < 0.5);
    assert_eq!(rarity.share(&Words::default(), &options[0]), 0.0);
}

#[test]
fn a_lead_is_measured_against_the_best_other() {
    assert_eq!(leads(&[0.9, 0.4, 0.5]), vec![0.4, -0.5, -0.4]);
    assert_eq!(leads(&[0.7]), vec![0.7]);
    assert_eq!(leads(&[]), Vec::<f64>::new());
}

#[test]
fn numbers_hold_only_finite_values() {
    let mut numbers = Numbers::default();
    numbers.set("words", 1.0 / 3.0);
    numbers.set("lost", f64::NAN);
    numbers.of_option("ui-polish", "first", 1.0);
    assert_eq!(
        numbers.into_value(),
        json!({ "words": 0.333333, "opt/ui-polish/first": 1.0 })
    );
}

#[test]
fn a_choice_with_an_option_that_cannot_be_named_gives_no_numbers_at_all() {
    let mut numbers = Numbers::default();
    numbers.of_option("ui-polish", "first", 1.0);
    numbers.of_option("a/b", "first", 1.0);
    assert_eq!(numbers.into_value(), json!({}));
}

#[test]
fn a_mention_is_the_whole_name_and_all_of_them_can_be_taken_out() {
    assert!(mentions("Read `Clean-Base` now", "clean-base"));
    assert!(!mentions("the clean-base-two thread", "clean-base"));
    assert!(!mentions("anything", ""));
    assert_eq!(
        without_mentions(
            "clean-base, then clean-base-two and CLEAN-BASE é",
            "clean-base"
        ),
        " , then clean-base-two and   é"
    );
}

#[test]
fn numbers_stand_beside_the_facts_under_the_key_of_their_question() {
    let state = with_numbers(
        json!({ "a": 1 }),
        vec![("which".to_owned(), json!({ "n": 2.0 }))],
    );
    assert_eq!(
        state,
        json!({ "a": 1, "_learning": { "which": { "n": 2.0 } } })
    );
    assert_eq!(
        with_numbers(json!({ "a": 1 }), Vec::new()),
        json!({ "a": 1 })
    );
}
