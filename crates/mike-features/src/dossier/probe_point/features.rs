use serde_json::{Map, Value, json};

use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::session_state::kind::is_transient_path;

const TEST_FOLDERS: [&str; 7] = [
    "/.cache/",
    "/scratch/",
    "test",
    "probe",
    "drill",
    "sandbox",
    "demo",
];

fn text<'a>(item: &'a Value, name: &str) -> &'a str {
    item.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn count(item: &Value, name: &str) -> usize {
    item.get(name)
        .and_then(Value::as_u64)
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or_default()
}

fn truth(item: &Value, name: &str) -> bool {
    item.get(name).and_then(Value::as_bool).unwrap_or_default()
}

pub fn of(item: &Value) -> Numbers {
    let prompt = text(item, "first_prompt");
    let lower = prompt.to_lowercase();
    let folder = text(item, "folder").to_lowercase();
    let launcher = text(item, "launched_by");
    let mut numbers = Map::new();
    let mut put = |name: &str, value: f64| {
        numbers.insert(name.to_owned(), json!(value));
    };
    put("prompt_size", size(prompt.chars().count()));
    put("prompt_words", size(prompt.split_whitespace().count()));
    put("asks_a_question", flag(prompt.contains('?')));
    put(
        "asks_for_a_fixed_reply",
        flag(
            [
                "reply with",
                "reply only",
                "say ",
                "answer with",
                "then say",
            ]
            .iter()
            .any(|p| lower.contains(p)),
        ),
    );
    put(
        "names_a_tool",
        flag(lower.contains("mcp__") || lower.contains(" tool")),
    );
    put(
        "starts_with_markup",
        flag(prompt.trim_start().starts_with('<')),
    );
    put(
        "pattern_matched",
        flag(truth(item, "probe_pattern_matched")),
    );
    put("folder_unknown", flag(folder.is_empty()));
    put(
        "folder_for_tests",
        flag(is_transient_path(&folder) || TEST_FOLDERS.iter().any(|part| folder.contains(part))),
    );
    put("launched_by_a_person", flag(launcher == "person"));
    put(
        "launched_by_a_program",
        flag(!launcher.is_empty() && launcher != "person"),
    );
    put("launcher_unknown", flag(launcher.is_empty()));
    put(
        "continues_a_session",
        flag(truth(item, "continues_a_session")),
    );
    put("codex", flag(text(item, "client") == "codex"));
    put("turns", size(count(item, "turn_count")));
    put("operator_prompts", size(count(item, "operator_prompts")));
    put("tool_calls", size(count(item, "tool_calls")));
    put("files_edited", size(count(item, "files_edited")));
    numbers
}
