use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::jev::{ACTED, CORRECTS, SITUATION};

const SHORTEST_WORD: usize = 4;
const MOST_WORDS: usize = 400;

fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= SHORTEST_WORD)
        .take(MOST_WORDS)
        .map(str::to_lowercase)
        .collect()
}

fn named_programs(memory: &str) -> BTreeSet<String> {
    memory
        .split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| span.split_whitespace().next())
        .map(|word| word.trim_start_matches("./").to_lowercase())
        .filter(|word| word.len() > 1)
        .collect()
}

fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(text).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn of_turns(state: &Value, field: &str) -> String {
    state["machine_turns_after"]["turns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|turn| text(&turn[field]))
        .collect::<Vec<_>>()
        .join("\n")
}

fn share_found(wanted: &BTreeSet<String>, seen: &BTreeSet<String>) -> f64 {
    if wanted.is_empty() {
        return 0.0;
    }
    wanted.intersection(seen).count() as f64 / wanted.len() as f64
}

fn size(count: usize) -> f64 {
    (count as f64).ln_1p()
}

fn yes(known: bool) -> f64 {
    f64::from(u8::from(known))
}

pub fn of(state: &Value) -> Value {
    let memory = text(&state["memory"]["text"]);
    let program = state.get("program_prompt").is_some();
    let prompt = text(
        &state[if program {
            "program_prompt"
        } else {
            "operator_prompt"
        }],
    );
    let calls = [
        text(&state["supplied_turn_tool_calls"]),
        of_turns(state, "tool_calls"),
    ]
    .join("\n");
    let replies = [text(&state["final_reply"]), of_turns(state, "final_reply")].join("\n");
    let files = text(&state["files_touched"]);
    let wanted = words(&memory);
    let programs = named_programs(&memory);
    let lower_calls = calls.to_lowercase();
    let run = programs
        .iter()
        .filter(|name| lower_calls.contains(name.as_str()))
        .count();
    let turns = state["machine_turns_after"]["turns"]
        .as_array()
        .map_or(0, Vec::len);
    json!({
        "memory_in_prompt": share_found(&wanted, &words(&prompt)),
        "memory_in_calls": share_found(&wanted, &words(&calls)),
        "memory_in_replies": share_found(&wanted, &words(&replies)),
        "memory_in_files": share_found(&wanted, &words(&files)),
        "names_programs": yes(!programs.is_empty()),
        "programs_in_calls": if programs.is_empty() { 0.0 } else { run as f64 / programs.len() as f64 },
        "memory_words": size(wanted.len()),
        "calls": size(calls.lines().filter(|line| !line.trim().is_empty()).count()),
        "machine_turns": size(turns),
        "files": size(files.lines().filter(|line| !line.trim().is_empty()).count()),
        "reply_words": size(words(&replies).len()),
        "from_program": yes(program),
    })
}

fn of_next_message(state: &Value) -> Value {
    let next = ["program_next_message", "operator_next_message"]
        .into_iter()
        .map(|key| text(&state[key]))
        .find(|next| !next.trim().is_empty())
        .unwrap_or_default();
    let said = words(&next);
    let mut numbers = of(state);
    numbers["next_message"] = json!(yes(!next.is_empty()));
    numbers["next_words"] = json!(size(said.len()));
    numbers["memory_in_next"] = json!(share_found(&words(&text(&state["memory"]["text"])), &said));
    numbers
}

pub fn by_question(state: &Value) -> Value {
    let numbers = of(state);
    let questions = [
        (SITUATION, numbers.clone()),
        (ACTED, numbers),
        (CORRECTS, of_next_message(state)),
    ]
    .into_iter()
    .map(|(question, numbers)| (question.to_owned(), numbers));
    Value::Object(questions.collect::<Map<_, _>>())
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
