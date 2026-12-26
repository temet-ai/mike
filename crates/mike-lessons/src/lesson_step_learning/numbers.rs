use serde_json::{Map, Value};

use crate::lesson_cache::InjectableLesson;
use crate::lesson_cache::wording::{Wording, terms};
use crate::lesson_delivery::step::Step;
use crate::llm::decisions::likeness::{Numbers, flag};

const KINDS: [&str; 4] = ["convention", "correction", "preference", "warning"];
const ENDINGS: [&str; 7] = ["", "s", "es", "ed", "ing", "ted", "ting"];

pub struct Seen<'a> {
    pub step: &'a Step,
    pub words: &'a str,
    pub task: &'a str,
}

fn is_form_of(word: &str, stage: &str) -> bool {
    word.strip_prefix(stage)
        .is_some_and(|ending| ENDINGS.contains(&ending))
}

fn names_the_work(step: &Step, lesson: &str) -> bool {
    let said = terms(lesson);
    step.did
        .iter()
        .any(|stage| said.iter().any(|word| is_form_of(word, stage)))
}

fn words_of(seen: &Seen<'_>) -> Wording {
    let named = [seen.step.files.join(" "), seen.step.checks.join(" ")];
    Wording::of(&format!("{} {}", seen.words, named.join(" ")))
}

pub fn of_step(seen: &Seen<'_>, lesson: &InjectableLesson, matched: f32) -> Value {
    let (step, task) = (words_of(seen), Wording::of(seen.task));
    let text = lesson.text.as_str();
    let mut beside = Numbers::default();
    beside.set("step_names_match", step.names_match(text));
    beside.set("step_words_match", step.words_match(text));
    beside.set("task_names_match", task.names_match(text));
    beside.set("task_words_match", task.words_match(text));
    beside.set("names_the_work", flag(names_the_work(seen.step, text)));
    beside.set("lesson_chars", text.chars().count() as f64);
    for kind in KINDS {
        beside.set(&format!("is_{kind}"), flag(lesson.kind == kind));
    }
    let own = [seen.step.flat(matched), beside.into_value()];
    let named: Map<String, Value> = own
        .into_iter()
        .filter_map(|numbers| match numbers {
            Value::Object(named) => Some(named),
            _ => None,
        })
        .flatten()
        .collect();
    Value::Object(named)
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
