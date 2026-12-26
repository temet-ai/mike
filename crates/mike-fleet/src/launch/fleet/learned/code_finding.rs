use std::collections::BTreeMap;

use serde_json::Value;

use super::features::{Features, all_text, items, says_any, share_named, text};
use crate::launch::fleet::hunks::words;

const PUTS_OFF: [&str; 8] = [
    "later",
    "follow-up",
    "out of scope",
    "todo",
    "for now",
    "no time",
    "separate",
    "cosmetic",
];
const PLAYS_DOWN: [&str; 6] = [
    "minor",
    "harmless",
    "tests pass",
    "already like this",
    "elsewhere",
    "same as",
];
const ARGUES: [&str; 6] = [
    "because",
    "comes from",
    "constant",
    "never",
    "only",
    "so that",
];

pub fn features(state: &Value) -> Features {
    let reason = text(state, "session_reason");
    let of_reason = words(reason);
    let shown = state.get("code_around").map(all_text).unwrap_or_default();
    let flagged = state.get("flagged_code").map(all_text).unwrap_or_default();
    Features::default()
        .count("reason", reason.len())
        .flag("puts_off", says_any(reason, &PUTS_OFF))
        .flag("plays_down", says_any(reason, &PLAYS_DOWN))
        .flag("argues", says_any(reason, &ARGUES))
        .number("reason_words_in_code", share_named(&of_reason, &shown))
        .number("reason_words_in_flagged", share_named(&of_reason, &flagged))
        .number(
            "reason_repeats_the_rule",
            share_named(&of_reason, text(state, "rule_says")),
        )
        .count(
            "names_found",
            items(state, "names_in_the_reason_that_the_file_has"),
        )
        .count(
            "names_absent",
            items(state, "names_in_the_reason_that_the_file_lacks"),
        )
        .count("lines", items(state, "lines"))
}

pub fn by_question<const N: usize>(
    state: &Value,
    questions: [&str; N],
) -> BTreeMap<String, Features> {
    let known = features(state);
    questions
        .into_iter()
        .map(|question| (question.to_owned(), known.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_reason_that_puts_off_reads_apart_from_one_that_argues_from_the_code() {
        let state = |reason: &str| {
            json!({
                "session_reason": reason,
                "code_around": ["3: let table_name = KINDS[0];"],
                "names_in_the_reason_that_the_file_has": [],
            })
        };
        let argues = features(&state(
            "table_name is a constant because it comes from KINDS",
        ));
        let puts_off = features(&state("Will do it later, tests pass"));
        assert_eq!(argues.get("argues"), Some(1.0));
        assert!(argues.get("reason_words_in_code") > puts_off.get("reason_words_in_code"));
        assert_eq!(puts_off.get("puts_off"), Some(1.0));
        assert_eq!(puts_off.get("argues"), Some(0.0));
    }
}
