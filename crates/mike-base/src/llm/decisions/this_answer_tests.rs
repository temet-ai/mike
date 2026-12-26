use serde_json::json;

use super::*;

fn noul(chance: f64) -> Answer {
    Answer::Noul {
        noul: chance,
        confidence: None,
    }
}

fn answers(chances: &[(&str, f64)]) -> BTreeMap<String, Answer> {
    chances
        .iter()
        .map(|(key, chance)| ((*key).to_owned(), noul(*chance)))
        .collect()
}

#[test]
fn a_call_about_several_items_is_read_for_the_one_it_names() {
    let call = answers(&[("pair_0", 0.1), ("pair_3", 0.9)]);
    let ask = json!({ THIS_QUESTION: "pair_3" });
    assert_eq!(this_answer(&call, &ask), Some(("pair_3", &noul(0.9))));
}

#[test]
fn a_call_about_several_items_that_names_none_is_not_guessed_at() {
    let call = answers(&[("pair_0", 0.1), ("pair_3", 0.9)]);
    assert_eq!(this_answer(&call, &json!({})), None);
    assert_eq!(
        this_answer(&call, &json!({ THIS_QUESTION: "pair_7" })),
        None
    );
}

#[test]
fn a_call_about_one_item_needs_no_name() {
    let call = answers(&[("pair_0", 0.1)]);
    assert_eq!(
        this_answer(&call, &Value::Null),
        Some(("pair_0", &noul(0.1)))
    );
    assert_eq!(this_answer(&BTreeMap::new(), &Value::Null), None);
}
