use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::super::fit::middle_out;
use super::super::prompt::by_stored_order;

pub const MARK: &str = "[unused1]";
const SIGNS: [&str; 6] = ["[unused", "[CLS]", "[SEP]", "[PAD]", "[MASK]", "[UNK]"];
const GONE: [&str; 2] = ["_learning", "turn_reaction_recorded_by_the_turn_judge"];
const MOST_OF_THE_QUESTION: usize = 500;
const NAMED_ONLY: usize = 30;
const LEAST_OF_A_PART: usize = 330;
const LIST_CHARS: usize = 1_500;
const MOST_OF_AN_OPTION: usize = 160;
const LEAST_OF_AN_OPTION: usize = 16;

enum Less {
    Chars(usize),
    Items(usize),
}

const LESS: [Less; 19] = [
    Less::Chars(3000),
    Less::Chars(2000),
    Less::Chars(1400),
    Less::Chars(1000),
    Less::Chars(700),
    Less::Chars(500),
    Less::Chars(360),
    Less::Chars(260),
    Less::Chars(190),
    Less::Chars(140),
    Less::Items(8),
    Less::Items(5),
    Less::Items(3),
    Less::Chars(110),
    Less::Chars(80),
    Less::Items(2),
    Less::Chars(60),
    Less::Items(1),
    Less::Chars(40),
];

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text)
        .inspect_err(|error| tracing::error!(%error, "decisions: a pattern of the reader is wrong"))
        .ok()
}

static PATH: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"\b([A-Za-z_]+)(?:\.([A-Za-z0-9_-]+)|\[(\d+)\])"));
static TIME: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)\.\d+(?:Z|\+00:00)?"));
static LONG_ID: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\b([0-9a-f]{8})(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b|\b([0-9a-f]{8})[0-9a-f]{32}\b")
});

pub struct Ask<'a> {
    pub axis: &'a str,
    pub instructions: &'a str,
    pub options: &'a [(String, String)],
    pub with_question: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Text {
    Whole(String),
    Part { facts: Value, own: String },
}

pub fn axis_name(axis: &str) -> String {
    let criterion = |part: &str| {
        part.strip_prefix('C')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let parts: Vec<&str> = axis
        .split('_')
        .map(|part| if criterion(part) { "C*" } else { part })
        .collect();
    parts.join("_")
}

fn without_signs(text: &str) -> Cow<'_, str> {
    if SIGNS.iter().any(|sign| text.contains(sign)) {
        return Cow::Owned(SIGNS.iter().fold(text.to_owned(), |text, sign| {
            text.replace(sign, &sign.replace('[', "("))
        }));
    }
    Cow::Borrowed(text)
}

fn tidy(text: &str) -> Cow<'_, str> {
    let text = without_signs(text);
    let short = match TIME.as_ref() {
        Some(time) => Cow::Owned(time.replace_all(&text, "$1").into_owned()),
        None => text,
    };
    match LONG_ID.as_ref() {
        Some(id) => match id.replace_all(&short, "$1$2") {
            Cow::Borrowed(_) => short,
            Cow::Owned(changed) => Cow::Owned(changed),
        },
        None => short,
    }
}

fn tidied(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(tidy(text).into_owned()),
        Value::Array(items) => Value::Array(items.iter().map(tidied).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, value)| !value.is_null() && !GONE.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), tidied(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn is_items(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(Value::is_object),
        Value::Object(map) => !map.is_empty() && map.values().all(Value::is_object),
        _ => false,
    }
}

fn in_stored_order(map: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut entries: Vec<_> = map.iter().collect();
    entries.sort_by(|(a, _), (b, _)| by_stored_order(a, b));
    entries
}

fn numbers(text: &str) -> Vec<&str> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = Vec::new();
    let mut before = None;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if !c.is_ascii_digit() {
            before = Some(c);
            at += c.len_utf8();
            continue;
        }
        let rest = &text[at..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let mut after = rest[end..].chars();
        let goes_on =
            after.next().is_some_and(|c| word(c) || c == '.') && after.next().is_some_and(word);
        if !before.is_some_and(|c| word(c) || c == '.') && !goes_on {
            found.push(&rest[..end]);
        }
        before = Some('0');
        at += end;
    }
    found
}

fn is_named(item: &Value, number: &str) -> bool {
    item.as_object().is_some_and(|map| {
        map.values().any(|value| match value {
            Value::String(text) => text == number,
            Value::Number(n) => !n.is_f64() && n.to_string() == number,
            _ => false,
        })
    })
}

fn named_by_path(state: &Map<String, Value>, instructions: &str) -> Option<(String, Value)> {
    PATH.as_ref()?
        .captures_iter(instructions)
        .find_map(|found| {
            let top = found.get(1)?.as_str();
            let items = state.get(top).filter(|items| is_items(items))?;
            let item = match items {
                Value::Object(map) => map.get(found.get(2)?.as_str()),
                Value::Array(list) => list.get(found.get(3)?.as_str().parse::<usize>().ok()?),
                _ => None,
            };
            Some((top.to_owned(), item?.clone()))
        })
}

fn named_by_number(state: &Map<String, Value>, instructions: &str) -> Option<(String, Value)> {
    let numbers = numbers(instructions);
    in_stored_order(state).into_iter().find_map(|(key, value)| {
        let list = value.as_array().filter(|_| is_items(value))?;
        let by_id = numbers
            .iter()
            .find_map(|number| list.iter().find(|item| is_named(item, number)));
        let by_place = || {
            let places = numbers.iter().filter(|_| key.contains("result"));
            places
                .filter_map(|number| number.parse::<usize>().ok()?.checked_sub(1))
                .find_map(|at| list.get(at))
        };
        Some((key.clone(), by_id.or_else(by_place)?.clone()))
    })
}

fn taken_out(state: &mut Map<String, Value>, instructions: &str) -> Option<Value> {
    let (key, item) =
        named_by_path(state, instructions).or_else(|| named_by_number(state, instructions))?;
    state.remove(&key);
    Some(json!({ key: item }))
}

fn names(item: &Value) -> Vec<&str> {
    match item {
        Value::String(text) => vec![text],
        Value::Object(map) => in_stored_order(map)
            .into_iter()
            .filter_map(|(_, value)| value.as_str())
            .collect(),
        _ => Vec::new(),
    }
}

struct Marks<'a> {
    options: &'a [(String, String)],
    found: Vec<usize>,
}

impl<'a> Marks<'a> {
    fn of(options: &'a [(String, String)]) -> Self {
        Self {
            options,
            found: Vec::new(),
        }
    }

    fn not_found(&self) -> Vec<usize> {
        let all = 0..self.options.len();
        all.filter(|at| !self.found.contains(at)).collect()
    }

    fn option(&self, name: &str) -> Option<usize> {
        self.options.iter().position(|(key, _)| key == name)
    }

    fn take(&mut self, item: &Value) -> bool {
        let new = names(item)
            .into_iter()
            .filter_map(|name| self.option(name))
            .find(|at| !self.found.contains(at));
        self.found.extend(new);
        new.is_some()
    }
}

fn written(value: &Value, marks: &mut Marks) -> String {
    match value {
        Value::Object(map) => {
            let holds = |value: &Value| value.is_object() || value.is_array();
            let (inner, plain): (Vec<_>, Vec<_>) = in_stored_order(map)
                .into_iter()
                .partition(|(_, v)| holds(v));
            let lines: Vec<String> = plain
                .into_iter()
                .chain(inner)
                .map(|(key, value)| {
                    let body = written(value, marks);
                    let gap = if holds(value) && body.contains('\n') {
                        "\n"
                    } else {
                        " "
                    };
                    format!("{key}:{gap}{body}")
                })
                .collect();
            lines.join("\n")
        }
        Value::Array(items) if items.is_empty() => "none".to_owned(),
        Value::Array(items) => {
            let lines: Vec<String> = items
                .iter()
                .map(|item| {
                    let sign = if marks.take(item) { MARK } else { "-" };
                    format!("{sign} {}", written(item, marks))
                })
                .collect();
            lines.join("\n")
        }
        Value::String(text) => text.trim().to_owned(),
        Value::Bool(true) => "yes".to_owned(),
        Value::Bool(false) => "no".to_owned(),
        Value::Null => "none".to_owned(),
        Value::Number(number) => number.to_string(),
    }
}

fn shorten(value: &mut Value, most: usize) {
    match value {
        Value::String(text) if text.len() > most => *text = middle_out(text, most),
        Value::Array(items) => items.iter_mut().for_each(|item| shorten(item, most)),
        Value::Object(map) => map.values_mut().for_each(|item| shorten(item, most)),
        _ => {}
    }
}

fn keep_fewer(value: &mut Value, most: usize, marks: &Marks) {
    match value {
        Value::Object(map) => map
            .values_mut()
            .for_each(|item| keep_fewer(item, most, marks)),
        Value::Array(items) => {
            items
                .iter_mut()
                .for_each(|item| keep_fewer(item, most, marks));
            let is_option = |item: &Value| {
                names(item)
                    .into_iter()
                    .any(|name| marks.option(name).is_some())
            };
            if items.len() > most && !items.iter().any(is_option) {
                let last = most / 2;
                let left_out = format!("({} more)", items.len() - most);
                items.splice(most - last..items.len() - last, [Value::String(left_out)]);
            }
        }
        _ => {}
    }
}

fn question(ask: &Ask) -> String {
    let axis = axis_name(ask.axis).replace('_', " ").replace('*', "");
    let words = tidy(ask.instructions);
    let words: String = words.chars().take(MOST_OF_THE_QUESTION).collect();
    format!("{}: {words}\n", axis.trim())
}

fn listed(options: &[(String, String)], which: &[usize], room: usize) -> String {
    let names: usize = which
        .iter()
        .map(|at| long(&options[*at].0) + long(MARK) + 4)
        .sum();
    let count = which.len().max(1);
    let each = (room.saturating_sub(names).min(LIST_CHARS) / count).min(MOST_OF_AN_OPTION);
    let lines = which.iter().map(|at| {
        let (key, means) = &options[*at];
        if which.len() > NAMED_ONLY || each < LEAST_OF_AN_OPTION {
            return format!("{MARK} {key}\n");
        }
        let means: String = means.chars().take(each).collect();
        format!("{MARK} {key}: {means}\n")
    });
    lines.collect()
}

fn long(text: &str) -> usize {
    text.chars().count()
}

fn fitted(facts: &mut Value, marks: &mut Marks, room: usize) -> Option<String> {
    let mut body = written(facts, marks);
    for less in &LESS {
        if long(&body) <= room {
            break;
        }
        match less {
            Less::Chars(most) => shorten(facts, *most),
            Less::Items(most) => keep_fewer(facts, *most, marks),
        }
        marks.found.clear();
        body = written(facts, marks);
    }
    (long(&body) <= room).then_some(body)
}

pub fn shared_text(facts: &Value, room: usize) -> String {
    let mut facts = facts.clone();
    let mut none = Marks::of(&[]);
    fitted(&mut facts, &mut none, room)
        .unwrap_or_else(|| middle_out(&written(&facts, &mut none), room))
}

fn marked_text(
    before: &str,
    facts: &Value,
    options: &[(String, String)],
    inside: bool,
    room: usize,
) -> (String, Vec<usize>) {
    let mut marks = Marks::of(options);
    if inside {
        written(facts, &mut marks);
    }
    let rest = marks.not_found();
    let top = format!(
        "{before}{}",
        listed(options, &rest, room.saturating_sub(long(before)))
    );
    if inside && !marks.found.is_empty() {
        marks.found.clear();
        let left = room.saturating_sub(long(&top));
        let body = fitted(&mut facts.clone(), &mut marks, left);
        let all_marked = rest.len() + marks.found.len() == options.len();
        if let Some(body) = body.filter(|_| all_marked) {
            return (top + &body, [rest, marks.found].concat());
        }
        let all: Vec<usize> = (0..options.len()).collect();
        let names = options.iter().map(|(key, _)| format!("{MARK} {key}\n"));
        let top = format!("{before}{}", names.collect::<String>());
        let left = room.saturating_sub(long(&top));
        return (top + &shared_text(facts, left), all);
    }
    let left = room.saturating_sub(long(&top));
    (top + &shared_text(facts, left), rest)
}

pub struct Facts(Map<String, Value>);

impl Facts {
    pub fn of(state: &Value) -> Self {
        Self(match tidied(state) {
            Value::Object(map) => map,
            Value::String(text) => Map::from_iter([("text".to_owned(), Value::String(text))]),
            other => Map::from_iter([("facts".to_owned(), other)]),
        })
    }
}

pub fn text_of(state: &Facts, ask: &Ask, room: usize, of: usize) -> (Text, Vec<String>) {
    let mut facts = state.0.clone();
    let item = if ask.axis.contains('*') {
        taken_out(&mut facts, &tidy(ask.instructions))
    } else {
        None
    };
    let facts = Value::Object(facts);
    let short = |text: &String| tidy(text).into_owned();
    let options: Vec<(String, String)> = ask
        .options
        .iter()
        .map(|(key, means)| (short(key), short(means)))
        .collect();
    let (text, marked) = if item.is_none() && !ask.with_question {
        let (text, marked) = marked_text("", &facts, &options, true, room);
        (Text::Whole(text), marked)
    } else {
        let natural = long(&written(&facts, &mut Marks::of(&[])));
        let each = room.saturating_sub(natural).max(room / 2) / of.max(1);
        let before = if ask.with_question {
            question(ask)
        } else {
            String::new()
        };
        let item = item.unwrap_or_else(|| json!({}));
        let each = each.max(LEAST_OF_A_PART);
        let (own, marked) = marked_text(&before, &item, &options, !ask.with_question, each);
        (Text::Part { facts, own }, marked)
    };
    let marked = marked.into_iter().map(|at| ask.options[at].0.clone());
    (text, marked.collect())
}
