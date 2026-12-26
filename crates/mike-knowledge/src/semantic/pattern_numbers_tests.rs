use serde_json::json;

use super::*;

#[test]
fn each_pattern_is_read_by_its_nearest_example_and_its_share_of_them() {
    let numbers = of_correction(&json!({
        "text": "you built the whole page again",
        "pattern_examples": [
            { "pattern": "too-much-built", "similarity": 0.8, "text": "you built the whole page" },
            { "pattern": "too-much-built", "similarity": 0.6, "text": "stop" },
            { "pattern": "wrong-file", "similarity": 0.7, "text": "that is the other file" },
        ],
    }));
    assert_eq!(numbers["opt/too-much-built/nearest"], 0.8);
    assert_eq!(numbers["opt/too-much-built/words"], 1.0);
    assert_eq!(numbers["opt/too-much-built/share"], 0.666667);
    assert_eq!(numbers["opt/wrong-file/nearest_lead"], -0.1);
    assert_eq!(numbers["opt/none/none_nearest"], 0.8);
}

#[test]
fn a_correction_without_examples_still_offers_none() {
    let numbers = of_correction(&json!({ "text": "no", "pattern_examples": [] }));
    assert_eq!(numbers["opt/none/none"], 1.0);
    assert_eq!(numbers["opt/none/none_nearest"], 0.0);
}
