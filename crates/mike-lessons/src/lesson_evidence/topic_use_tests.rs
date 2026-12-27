use super::*;
use crate::lesson_evidence::reviews::{FILED_APART, TOPIC_TAKEN_OVER};
use crate::llm::decisions::learning::example::checked;
use crate::llm::decisions::learning::origin_read;

fn used(one: &str, other: &str) -> TopicsUsed {
    let sample = |id, text: &str| {
        Json(vec![Sample {
            id,
            text: text.to_owned(),
        }])
    };
    TopicsUsed {
        source: FILED_APART.to_owned(),
        same: false,
        project_id: 3,
        one_topic: one.to_owned(),
        other_topic: other.to_owned(),
        one: 4,
        other: 9,
        session_id: Some(5),
        at: DateTime::UNIX_EPOCH,
        group_key: "session:5".to_owned(),
        one_lessons: 1,
        other_lessons: 6,
        one_samples: sample(4, "\nTag the image first.\nThen push it."),
        other_samples: sample(9, "Sweep the build folder at night."),
        one_shipped: false,
        other_shipped: false,
        distance: Some(0.4),
        origins: Json(vec![origin_read("lesson", 4, "x")]),
    }
}

#[test]
fn topics_an_author_kept_apart_are_the_question_mike_would_ask_with_the_answer_no()
-> anyhow::Result<()> {
    let example = of_topics_used(&used("build-tags", "build-sweep"))
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    checked(std::slice::from_ref(&example))?;
    assert_eq!(
        (example.axis.as_str(), example.target.as_str()),
        ("candidate_*", "false")
    );
    assert_eq!(example.item_key, "topics:3/build-sweep|build-tags");
    assert_eq!(
        example.features["closeness"],
        json!(0.0),
        "too far to be counted as near"
    );
    let ask = example.ask.unwrap_or_default();
    assert_eq!(
        ask["state"]["topic"]["topic"], "build-tags",
        "the smaller topic is asked about"
    );
    assert_eq!(
        ask["state"]["topic"]["sample_lessons"],
        json!(["Tag the image first."])
    );
    assert_eq!(ask["state"]["candidates"][0]["topic"], "build-sweep");
    Ok(())
}

#[test]
fn a_topic_that_was_taken_over_answers_yes_and_keeps_its_closeness() {
    let row = TopicsUsed {
        source: TOPIC_TAKEN_OVER.to_owned(),
        same: true,
        distance: Some(0.1),
        ..used("deploy-check", "deploy")
    };
    let example = of_topics_used(&row);
    assert_eq!(
        example.map(|e| (e.target, e.source, e.features["closeness"].clone())),
        Some(("true".to_owned(), TOPIC_TAKEN_OVER.to_owned(), json!(0.9)))
    );
}

#[test]
fn topics_that_mike_would_never_compare_are_no_example() {
    assert_eq!(
        of_topics_used(&used("wright", "mail")),
        None,
        "no shared word, not near"
    );
    assert_eq!(
        of_topics_used(&used("deploy check", "deploy-check")),
        None,
        "the same name needs no question"
    );
}

#[test]
fn a_question_that_was_asked_keeps_its_own_numbers_time_and_answer() -> anyhow::Result<()> {
    let example = of_topics_used(&used("build-tags", "build-sweep"))
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    let decided_at = DateTime::UNIX_EPOCH + chrono::Duration::days(2);
    let asked = AskedTopics {
        item_key: example.item_key.clone(),
        decided_at,
        incumbent: Some("true".to_owned()),
        features: json!({ "closeness": 0.8 }),
    };
    let taken = as_asked(example.clone(), &asked);
    checked(std::slice::from_ref(&taken))?;
    assert_eq!(
        (taken.decided_at, taken.available_at),
        (decided_at, example.available_at)
    );
    assert_eq!(taken.features, json!({ "closeness": 0.8 }));
    assert_eq!(
        (taken.incumbent.as_deref(), taken.target.as_str()),
        (Some("true"), "false")
    );
    let ask = taken.ask.unwrap_or_default();
    assert_eq!(
        ask,
        json!({ "origins": [origin_read("lesson", 4, "x")] }),
        "the live call has the text"
    );
    Ok(())
}
