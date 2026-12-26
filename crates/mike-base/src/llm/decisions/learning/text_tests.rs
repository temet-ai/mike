use serde_json::{Value, json};

use super::text::{Given, digest_of, digest_of_text, made_from, origin_read, origin_there};

fn a_text() -> Value {
    made_from(
        json!({"state": {"b": 1.0, "a": "words"}, "questions": {"q": {}}, "question_key": "q"}),
        [origin_read("lesson", 41, "words"), origin_there("turn", 7)],
    )
}

#[test]
fn a_text_is_split_from_the_rows_it_came_from() -> Result<(), String> {
    let given = Given::read(&a_text())?;

    assert_eq!(
        given.origins,
        json!([origin_read("lesson", 41, "words"), {"kind": "turn", "id": "7", "digest": "here"}])
    );
    let text = given.text.unwrap_or_default();
    assert_eq!(text.get("origins"), None);
    assert_eq!(text["question_key"], "q");
    assert_eq!(given.digest, digest_of_text(&text));
    Ok(())
}

#[test]
fn a_reference_carries_a_digest_and_no_text() -> Result<(), String> {
    let digest = digest_of(&json!({"a": "words", "b": 1.0}), &json!({"q": {}}));
    let reference = made_from(json!({"digest": digest}), [origin_there("turn", 7)]);

    let given = Given::read(&reference)?;

    assert_eq!((given.text, given.digest.as_ref()), (None, Some(&digest)));
    assert_eq!(digest_of_text(&a_text()), Some(digest));
    Ok(())
}

#[test]
fn an_example_can_name_its_rows_and_give_no_text() -> Result<(), String> {
    let named = Given::read(&made_from(json!({}), [origin_there("session", 7)]))?;

    assert_eq!((named.text, named.digest), (None, None));
    assert_eq!(named.origins, json!([origin_there("session", 7)]));
    Ok(())
}

#[test]
fn what_cannot_be_traced_or_checked_is_refused() {
    let text = json!({"state": {}, "questions": {}});
    for ask in [
        text.clone(),
        made_from(text.clone(), []),
        made_from(text.clone(), [origin_there("turn", " ")]),
        made_from(text, [json!({"kind": "turn", "id": "7"})]),
        made_from(json!({"digest": "abc"}), [origin_there("turn", 7)]),
        made_from(json!({"digest": "Z".repeat(64)}), [origin_there("turn", 7)]),
    ] {
        assert!(Given::read(&ask).is_err(), "{ask}");
    }
}
