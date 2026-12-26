use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::blind::Opened;
use super::shown::{about, shown};

fn opened(point: &str, question_key: &str, question: Value, facts: Value) -> Opened {
    let offered = json!([
        { "answer": "yes", "value": "true" }, { "answer": "no", "value": "false" },
        { "answer": "unsure", "value": "unsure" },
    ]);
    Opened {
        number: 12,
        point: point.to_owned(),
        drawn_at: Utc::now(),
        closes_at: Utc::now(),
        decided_at: Utc::now(),
        session_uuid: Uuid::nil(),
        session_name: "page work".to_owned(),
        session_project: "app".to_owned(),
        question_key: question_key.to_owned(),
        question,
        offered,
        facts,
        operator_turn_id: None,
        missing: vec!["project".to_owned()],
        cut: Vec::new(),
    }
}

fn answers(check: Opened) -> Vec<(String, String)> {
    let choices = shown(check, "A decision").answers.into_iter();
    choices.map(|c| (c.answer, c.description)).collect()
}

#[test]
fn about_keeps_the_part_that_was_asked_and_what_all_parts_share() {
    let units = json!({
        "folder": "x",
        "units": { "unit_0": { "sentence": "other" }, "unit_1": { "sentence": "do it" } },
    });
    assert_eq!(
        Value::Object(about(&units, "unit_1")),
        json!({ "folder": "x", "sentence": "do it" })
    );
    let turns =
        json!({ "turns": [{ "turn_id": 3, "said": "no" }, { "turn_id": 5, "said": "yes" }] });
    assert_eq!(
        Value::Object(about(&turns, "turn_5")),
        json!({ "turn_id": 5, "said": "yes" })
    );
    let word = json!({ "word": "robust" });
    assert_eq!(Value::Object(about(&word, "used_as_weasel")), word);
}

#[test]
fn shown_gives_the_words_to_type_and_what_each_means() {
    let question = json!({
        "type": "noul", "instructions": "Is state.message a nudge?",
        "criteria": { "true": "It only nudges.", "false": "It adds something." },
    });
    let facts = json!({ "message": "go on", "previous_reply_tail": null });
    let check = opened("prod_detect", "only_nudge", question, facts);
    let page = json!(shown(check.clone(), "A decision"));
    assert_eq!(page["question"]["type"], "yes_no");
    assert_eq!(
        page["question"]["instructions"],
        "Does this message only tell the session to go on, with nothing new in it?"
    );
    assert_eq!(page["facts"], json!({ "message": "go on" }));
    assert_eq!(page["missing"], json!(["previous_reply_tail", "project"]));
    let words = answers(check);
    assert_eq!(words[0], ("yes".to_owned(), "It only nudges.".to_owned()));
    assert_eq!(words[1], ("no".to_owned(), "It adds something.".to_owned()));
    assert_eq!(words[2].0, "unsure");
}

#[test]
fn shown_reads_a_level_by_its_place_and_asks_a_fact_as_a_fact() {
    let score =
        json!({ "type": "score", "instructions": "How good?", "criteria": ["bad", "good"] });
    let check = Opened {
        offered: json!([{ "answer": "0", "value": "0" }, { "answer": "1", "value": "1" }]),
        ..opened("a_new_point", "quality", score, json!({ "end": "x" }))
    };
    assert_eq!(
        shown(check.clone(), "A decision").question.instructions,
        "How good?"
    );
    assert_eq!(answers(check)[1], ("1".to_owned(), "good".to_owned()));

    let reported = json!({
        "type": "noul", "instructions": "Judge by what the text reports.",
        "criteria": { "true": "It reports a commit id.", "false": "It only claims it." },
    });
    let facts = json!({ "assistant_turn_end": "It is live." });
    let check = opened("turn_judge", "shipment_happened", reported, facts);
    assert!(answers(check)[0].1.starts_with("It happened"));
}

#[test]
fn shown_gives_nothing_away_about_what_mike_answered() {
    let question = json!({ "type": "noul", "instructions": "?", "criteria": {} });
    let page = json!(shown(
        opened("directive", "unit_1", question, json!({})),
        "A decision"
    ));
    let mut names: Vec<&String> = page
        .as_object()
        .into_iter()
        .flat_map(|page| page.keys())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "answers",
            "closes_at",
            "cut",
            "decided_at",
            "drawn_at",
            "facts",
            "label",
            "missing",
            "number",
            "point",
            "question",
            "session"
        ]
    );
}
