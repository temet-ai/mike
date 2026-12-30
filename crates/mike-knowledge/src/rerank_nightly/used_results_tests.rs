use serde_json::json;

use super::*;
use crate::llm::decisions::learning::origin_read;

fn search(used: &[&str]) -> UsedSearch {
    UsedSearch {
        event_id: 7,
        session_id: 3,
        family: "session:2".to_owned(),
        query: "cache rules".to_owned(),
        returned: json!([
            { "reference": "turn:1", "score": 0.03, "rerank_score": 1.0, "shown": "a turn" },
            { "reference": "lesson:a", "score": 0.02, "rerank_score": 0.5, "shown": "the cache rules" },
            { "reference": "note:b", "score": 0.01 },
        ]),
        used_references: used.iter().map(|u| (*u).to_owned()).collect(),
        asked_at: DateTime::UNIX_EPOCH,
        known_at: DateTime::UNIX_EPOCH + Duration::hours(2),
        first_ten: Some(json!([
            { "reference": "turn:1", "position": 1, "query_score": 1.0, "turn_score": null, "relevant": true },
            { "reference": "lesson:a", "position": 2, "query_score": 0.5, "turn_score": 0.1, "relevant": false },
        ])),
        turn_prompt: Some("why is the cache cold".to_owned()),
        answers: Some(json!({ "result_1": { "noul": 0.9 }, "result_2": { "noul": 0.2 } })),
        record_id: Some(55),
        asked_state: Some(json!({ "query": "cache rules" })),
        asked_questions: Some(
            json!({ "result_1": { "type": "noul" }, "result_2": { "type": "noul" } }),
        ),
        decided_as: None,
        decided_on: None,
        turn_id: Some(40),
        named: Json(BTreeMap::from([
            ("turn:1".to_owned(), Some(origin_there("turn", 1))),
            (
                "lesson:a".to_owned(),
                Some(origin_read("lesson", 12, "Keep the cache warm.")),
            ),
        ])),
    }
}

fn origins(row: &NewExample) -> Vec<(String, String)> {
    let ask = row.ask.clone().unwrap_or_default();
    ask["origins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row["kind"].as_str()?.to_owned(),
                row["id"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

#[test]
fn a_used_result_is_relevant_and_the_others_are_left_open() {
    let rows = search(&["lesson:a"]).of_results();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        (row.axis.as_str(), row.target.as_str()),
        ("result_*", "true")
    );
    assert_eq!(row.item_key, "search_event:7/result:lesson:a");
    assert_eq!(row.incumbent.as_deref(), Some("false"));
    assert_eq!(row.available_at, DateTime::UNIX_EPOCH + Duration::hours(2));
}

#[test]
fn a_graded_result_leads_back_to_the_whole_page_that_was_asked() {
    let asked = search(&["lesson:a"]);
    let row = &asked.of_results()[0];
    assert_eq!(row.source_key, "search_event:7/record:55/result_2");
    let ask = row.ask.clone().unwrap_or_default();
    assert_eq!(Some(&ask["state"]), asked.asked_state.as_ref());
    assert_eq!(Some(&ask["questions"]), asked.asked_questions.as_ref());

    let never_asked = UsedSearch {
        record_id: None,
        asked_state: None,
        asked_questions: None,
        ..asked
    };
    let row = &never_asked.of_results()[0];
    assert_eq!(row.source_key, "search_event:7");
    let ask = row.ask.clone().unwrap_or_default();
    assert_eq!(ask[THIS_QUESTION], "result_2");
    assert_eq!(ask["state"]["query"], "cache rules");
    assert_eq!(ask["state"]["results"].as_array().map(Vec::len), Some(1));
    assert_eq!(ask["state"]["results"][0]["text"], "the cache rules");
}

#[test]
fn the_highest_placed_used_result_is_the_one_the_order_should_have_led_with() {
    let row = search(&["note:b", "lesson:a"])
        .of_order()
        .unwrap_or_else(|| {
            panic!("expected an example of the order");
        });
    assert_eq!(row.target, "result_2");
    assert_eq!(row.incumbent.as_deref(), Some("result_1"));
    assert!(row.features["opt/result_3/place"].is_number());
    let ask = row.ask.unwrap_or_default();
    let offered = &ask["questions"][AXIS]["criteria"];
    assert_eq!(offered["result_2"], "lesson:a");
    assert_eq!(ask["state"]["results"][1]["shown"], "the cache rules");
}

#[test]
fn a_page_whose_texts_were_not_kept_has_no_question_to_train_on() {
    let bare = UsedSearch {
        returned: json!([{ "reference": "turn:1" }, { "reference": "note:b" }]),
        ..search(&["note:b"])
    };
    let row = bare.of_order().unwrap_or_else(|| {
        panic!("expected an example of the order");
    });
    assert_eq!(row.target, "result_2");
    assert!(row.ask.is_some_and(|ask| ask.get("questions").is_none()));
}

#[test]
fn a_search_a_model_ordered_is_read_in_the_order_before_it() {
    let before = json!({ "results": [
        { "reference": "lesson:a", "shown": "the cache rules" },
        { "reference": "turn:1", "shown": "a turn" },
    ] });
    let ordered = UsedSearch {
        decided_as: Some(Uuid::from_u128(9)),
        decided_on: Some(before),
        ..search(&["lesson:a"])
    };
    let row = ordered.of_order().unwrap_or_else(|| {
        panic!("expected an example of the order");
    });
    assert_eq!(row.target, "result_1");
    assert_eq!(row.incumbent.as_deref(), Some("result_2"));
    assert_eq!(row.item_key, item_key(&subject_key(Uuid::from_u128(9))));
    let unknown = UsedSearch {
        decided_on: None,
        ..ordered
    };
    assert!(unknown.of_order().is_none());
}

#[test]
fn a_search_whose_used_result_was_never_shown_says_nothing_about_the_order() {
    assert!(search(&["turn:99"]).of_order().is_none());
    assert!(examples(&search(&["turn:99"])).is_empty());
}

#[test]
fn an_example_names_every_row_whose_text_it_was_made_from_and_holds_none_of_it() {
    let rows = examples(&search(&["lesson:a"]));
    let named = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(kind, id)| ((*kind).to_owned(), (*id).to_owned()))
            .collect()
    };
    let asked = [("session", "3"), ("turn", "40")];
    let one = [asked[0], asked[1], ("lesson", "12")];
    let all = [asked[0], asked[1], ("turn", "1"), ("lesson", "12")];
    let found: Vec<_> = rows.iter().map(origins).collect();
    assert_eq!(found, [named(&one), named(&all)]);
    for row in rows {
        let ask = row.without_its_text().ask.unwrap_or_default().to_string();
        assert!(!ask.contains("cache"), "{ask}");
    }
}

#[test]
fn a_result_whose_lesson_was_reworded_or_deleted_teaches_nothing() {
    let mut gone = search(&["lesson:a"]);
    gone.named.insert("lesson:a".to_owned(), None);
    assert!(examples(&gone).is_empty());
}
