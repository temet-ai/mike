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
