use super::super::evidence::Supply;
use super::super::examples::examples;
use super::super::test_data::{at, evidence, read_by_a_session, receipt, supply};
use super::*;
use crate::llm::decisions::learning::origin_read;

fn said(asked: impl Fn(&mut Supply)) -> Vec<[String; 4]> {
    let mut given = [supply(1, 7, 1, 0), supply(2, 7, 2, 10), supply(3, 7, 3, 20)];
    given.iter_mut().for_each(asked);
    let [first, second, third] = given;
    let found = examples(
        &evidence(&[
            (first, receipt(1, "used", 1)),
            (second, receipt(2, "not_applicable", 11)),
            (third, receipt(3, "applied", 21)),
        ]),
        at(100),
    );
    found
        .iter()
        .flat_map(rows_of)
        .map(|row| {
            let incumbent = row.incumbent.unwrap_or_else(|| "unknown".to_owned());
            [row.item_key, row.axis, row.target, incumbent]
        })
        .collect()
}

fn asked(model: &str, chance: f64) -> impl Fn(&mut Supply) {
    move |supply| {
        supply.asked_model = Some(model.to_owned());
        supply.asked_chance = Some(chance);
    }
}

#[test]
fn an_example_has_a_row_only_for_what_the_receipt_settled_and_the_answer_our_reader_logged() {
    let wanted = |incumbent| {
        [
            ["supplied_item:1", "applicable", "true", incumbent],
            ["supplied_item:1", "used", "true", "unknown"],
            ["supplied_item:2", "applicable", "false", incumbent],
            ["supplied_item:3", "applicable", "true", incumbent],
        ]
        .map(|row| row.map(str::to_owned))
    };
    assert_eq!(said(asked("local/small", 0.8)), wanted("true"));
    assert_eq!(said(asked("local/small", 0.2)), wanted("false"));
    assert_eq!(said(asked("typesafe/other", 0.8)), wanted("unknown"));
}

#[test]
fn being_sent_or_drawn_is_no_answer_of_the_reader() {
    for chance in [1.0, 0.05] {
        let rows = said(|supply| supply.chance = chance);
        assert!(rows.iter().all(|row| row[3] == "unknown"), "{rows:?}");
    }
}

#[test]
fn a_situational_lesson_that_is_about_the_work_was_asked_more_than_the_log_shows() {
    let situational = |chance: f64| {
        said(move |supply| {
            supply.lesson = "Before you push, run `scripts/cx`".to_owned();
            asked("local/small", chance)(supply);
        })
    };
    assert_eq!(situational(0.8)[0][3], "unknown");
    assert_eq!(situational(0.2)[0][3], "false");
}

#[test]
fn an_example_names_its_lesson_and_every_turn_it_was_made_from_and_holds_no_text() {
    let mut given = supply(1, 7, 1, 0);
    given.turns = vec![41, 42];
    let as_read = origin_read("lesson", 7, &given.lesson);
    given.lesson_row = Some(as_read.clone());
    let found = examples(&evidence(&[(given, receipt(1, "used", 1))]), at(100));
    let asks: Vec<Value> = found
        .iter()
        .flat_map(rows_of)
        .filter_map(|row| row.ask)
        .collect();
    assert_eq!(asks.len(), 2);
    for ask in asks {
        assert_eq!(
            ask["origins"],
            json!([as_read, origin_there("turn", 41), origin_there("turn", 42),])
        );
        assert_eq!(ask["digest"].as_str().map(str::len), Some(64));
        assert_eq!(ask.as_object().map(serde_json::Map::len), Some(2));
    }
}

#[test]
fn a_lesson_whose_words_were_not_read_is_named_without_a_digest_so_that_it_is_refused() {
    let found = examples(
        &evidence(&[(supply(1, 7, 1, 0), receipt(1, "used", 1))]),
        at(100),
    );
    let ask = rows_of(&found[0]).remove(0).ask.unwrap_or_default();
    assert_eq!(ask["origins"][0]["id"], "7");
    assert_eq!(ask["origins"][0]["digest"], Value::Null);
}

#[test]
fn a_lesson_that_stayed_back_has_a_source_and_a_key_of_its_own() {
    let mut given = evidence(&[(supply(4, 7, 1, 0), receipt(4, "applied", 1))]);
    given.kept_back = vec![super::super::test_data::kept_back(4, 7, 2, (5, false))];
    let rows: Vec<_> = examples(&given, at(100))
        .iter()
        .flat_map(rows_of)
        .map(|row| (row.item_key, row.source, row.target, row.incumbent))
        .collect();
    let named = |key: &str, source: &str, target: &str, incumbent: Option<&str>| {
        let incumbent = incumbent.map(str::to_owned);
        (
            key.to_owned(),
            source.to_owned(),
            target.to_owned(),
            incumbent,
        )
    };
    assert_eq!(
        rows,
        [
            named("supplied_item:4", SOURCE, "true", None),
            named("lesson_candidate:4", KEPT_BACK, "false", Some("false")),
        ]
    );
}

#[test]
fn a_lesson_an_old_decision_kept_back_has_a_source_of_its_own() {
    let mut old = supply(-4, 7, 1, 0);
    old.stayed_back = true;
    let found = examples(&evidence(&[(old, receipt(-4, "applied", 1))]), at(100));
    let row = rows_of(&found[0]).remove(0);
    assert_eq!(
        (row.item_key.as_str(), row.source.as_str()),
        ("lesson_candidate:4", PAST_HOLD)
    );
}

#[test]
fn what_a_session_read_is_not_given_back_to_the_examples_it_came_from() {
    let mut old = supply(-4, 7, 1, 0);
    old.stayed_back = true;
    let read = read_by_a_session(receipt(-4, "applied", 1), (true, false, None));
    let found = examples(&evidence(&[(old, read)]), at(100));
    assert_eq!(found.len(), 1);
    assert_eq!(rows_of(&found[0]), []);
}
