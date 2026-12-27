use super::*;

fn asks(a: &str, b: &str, adds: bool) -> TwoAsks {
    TwoAsks {
        session_id: 3,
        family: "session:2".to_owned(),
        turn_a: 11,
        turn_b: 12,
        text_a: a.to_owned(),
        text_b: b.to_owned(),
        at_a: DateTime::UNIX_EPOCH,
        at_b: DateTime::UNIX_EPOCH + Duration::minutes(4),
        adds,
        replaces: false,
        alike: 0.7,
        distance: 0.1,
        origins: sqlx::types::Json(Vec::new()),
    }
}

#[test]
fn an_ask_sent_again_is_the_same_request_and_the_operator_said_so() {
    let row = example(&asks(
        "show the red marker on the map",
        "show the red marker on the map now",
        false,
    ));
    assert_eq!(
        (row.target.as_str(), row.source.as_str()),
        ("true", "ask_sent_again")
    );
    assert_eq!(
        (row.axis.as_str(), row.writer.as_str()),
        ("pair_*", "operator")
    );
    assert_eq!(row.item_key, "asks:11+12");
    assert_eq!(row.features["cosine"], 0.9);
}

#[test]
fn an_added_ask_is_another_request_and_its_adding_words_are_hidden() {
    let row = example(&asks(
        "show the red marker on the map",
        "Ok, also show the other icons",
        true,
    ));
    assert_eq!(row.target, "false");
    let shown = row.ask.unwrap_or_default();
    assert_eq!(
        shown["state"]["pairs"][0]["message_b"],
        "show the other icons"
    );
}

#[test]
fn a_message_sent_in_place_of_another_is_the_same_request_however_unlike_the_words() {
    let sent = TwoAsks {
        replaces: true,
        ..asks(
            "show the red marker on the map",
            "draw the icons first",
            false,
        )
    };
    let row = example(&sent);
    assert_eq!(
        (row.target.as_str(), row.source.as_str()),
        ("true", "ask_replaced")
    );
    let added = TwoAsks { adds: true, ..sent };
    assert_eq!(example(&added).source, "ask_added");
}

#[test]
fn one_verdict_is_observed_and_the_others_are_withdrawn() {
    for (adds, replaces) in [(false, false), (false, true), (true, false)] {
        let asks = TwoAsks {
            replaces,
            ..asks(
                "show the red marker on the map",
                "also show the red marker on the map",
                adds,
            )
        };
        let row = example(&asks);
        let (gone, stands): (Vec<_>, Vec<_>) = observations(&asks)
            .into_iter()
            .partition(|one| one.withdrawn);
        let [stands] = stands.as_slice() else {
            panic!("expected one verdict that stands: {stands:?}");
        };
        assert_eq!(
            (stands.source, stands.value.as_deref()),
            (row.source.as_str(), Some(row.target.as_str()))
        );
        assert_eq!(
            (&stands.axis, &stands.item_key, &stands.source_key),
            (&row.axis, &row.item_key, &row.source_key)
        );
        assert_eq!(gone.len(), 2);
        assert!(gone.iter().all(|one| one.source != stands.source));
        assert!(gone.iter().all(|one| one.source_key == stands.source_key));
    }
}

#[test]
fn numbers_are_the_same_whichever_message_comes_first() {
    let (a, b) = (
        "put the map on the left",
        "do not put the map on the left of #12",
    );
    assert_eq!(numbers(a, b, 0.8), numbers(b, a, 0.8));
    assert_eq!(numbers(a, b, 0.8)["turned_round"], 1.0);
    assert_eq!(numbers(a, a, 1.0)["overlap"], 1.0);
}

#[test]
fn the_words_that_add_are_only_read_at_the_start() {
    assert_eq!(without_adding_words("one more thing: ship it"), ": ship it");
    assert_eq!(
        without_adding_words("ship it, also today"),
        "ship it, also today"
    );
    assert_eq!(
        without_adding_words("alsoran is a word"),
        "alsoran is a word"
    );
}

#[test]
fn a_pair_is_a_yes_or_no_question_and_its_numbers_name_no_option() {
    let numbers = numbers("put the map on the left", "the map goes left", 0.8);
    let named = numbers.as_object().cloned().unwrap_or_default();
    assert!(!named.is_empty());
    assert!(named.keys().all(|name| !name.contains('/')));
}
