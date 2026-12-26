use serde_json::json;

use super::*;

fn noul(text: &str) -> Question {
    Question::Noul {
        instructions: text.to_owned(),
        criteria: NoulCriteria {
            yes: "yes".to_owned(),
            no: "no".to_owned(),
        },
    }
}

#[test]
fn question_serialises_in_the_wire_shape() {
    let value = serde_json::to_value(noul("q")).unwrap_or_default();
    assert_eq!(
        value,
        json!({"type": "noul", "instructions": "q", "criteria": {"true": "yes", "false": "no"}})
    );
}

#[test]
fn noul_shaped_serialises_object_parts_as_a_noul_and_omits_absent_criteria() {
    let bare = serde_json::to_value(point::noul_shaped(json!({"question": "q"}), None))
        .unwrap_or_default();
    assert_eq!(
        bare,
        json!({"type": "noul", "instructions": {"question": "q"}})
    );
    let full = serde_json::to_value(point::noul_shaped(
        json!("q"),
        Some(json!({"true": {"what": "a"}, "false": {"what": "b"}})),
    ))
    .unwrap_or_default();
    assert_eq!(
        full,
        json!({"type": "noul", "instructions": "q", "criteria": {"true": {"what": "a"}, "false": {"what": "b"}}})
    );
}
