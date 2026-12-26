use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::features::{Features, all_text, items, says_any, share_named, text};
use crate::launch::fleet::hunks::words;

const VAGUE: [&str; 6] = ["wip", "fixes", "update", "misc", "changes", "cleanup"];

fn areas(state: &Value) -> BTreeSet<String> {
    state
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|file| file.get("is_generated") != Some(&Value::Bool(true)))
        .filter_map(|file| {
            let path = text(file, "path");
            path.rsplit_once('/').map(|(folder, _)| folder.to_owned())
        })
        .collect()
}

pub fn features(state: &Value) -> Features {
    let message = text(state, "commit_message");
    let subject = message.lines().next().unwrap_or_default();
    let said = words(message);
    let paths = state
        .get("files")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .map(|file| text(file, "path"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let names = state
        .get("names_the_diff_defines")
        .map(all_text)
        .unwrap_or_default();
    let shown = state
        .get("share_of_the_change_shown")
        .and_then(Value::as_f64);
    Features::default()
        .count("message", message.len())
        .count("subject", subject.len())
        .flag("is_vague", said.len() < 6 && says_any(message, &VAGUE))
        .number(
            "message_words_in_hunks",
            share_named(&said, text(state, "hunks")),
        )
        .number("message_words_in_paths", share_named(&said, &paths))
        .number("names_in_message", share_named(&words(&names), message))
        .number(
            "message_words_in_task",
            share_named(&said, text(state, "task")),
        )
        .count("files", items(state, "files"))
        .count("folders", areas(state).len())
        .count("names", items(state, "names_the_diff_defines"))
        .count("files_not_shown", items(state, "files_not_shown"))
        .number("shown", shown.unwrap_or(0.0))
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
    fn a_message_about_the_change_shares_its_words_and_folders_count_once() {
        let state = |message: &str| {
            json!({
                "commit_message": message,
                "files": [
                    {"path": "src/parser/a.rs", "is_generated": false},
                    {"path": "src/parser/b.rs", "is_generated": false},
                    {"path": "web/Cargo.lock", "is_generated": true},
                ],
                "hunks": "+fn read_quotes() { parser }",
                "names_the_diff_defines": ["read_quotes"],
                "share_of_the_change_shown": 1.0,
            })
        };
        let good = features(&state("The parser learns read_quotes"));
        let vague = features(&state("misc changes"));
        assert!(good.get("message_words_in_hunks") > vague.get("message_words_in_hunks"));
        assert_eq!(good.get("names_in_message"), Some(1.0));
        assert_eq!(good.get("folders"), Some(2.0_f64.ln()));
        assert_eq!(vague.get("is_vague"), Some(1.0));
    }
}
