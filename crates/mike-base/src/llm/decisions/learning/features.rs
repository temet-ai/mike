use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::example::{MOST_FEATURES, axis_of};
use super::model::rounded;

pub const OWN_NUMBERS: &str = "_learning";

const DEEPEST: usize = 4;
const WORD_PLACES: u64 = 256;
const MOST_WORDS: usize = 400;
const MOST_TEXTS: usize = 40;
const MOST_BEFORE_WORDS: usize = MOST_FEATURES / 2;
const LONGEST_CATEGORY: usize = 24;
const ITEM: &str = "item";

pub fn stripped(mut state: Value) -> Value {
    if let Some(fields) = state.as_object_mut() {
        fields.remove(OWN_NUMBERS);
    }
    state
}

pub fn features_of(question_key: &str, state: &Value) -> Value {
    if let Some(by_question) = state.get(OWN_NUMBERS) {
        let own = by_question.get(question_key).and_then(Value::as_object);
        let numbers = own
            .into_iter()
            .flatten()
            .filter(|(_, value)| value.is_number());
        return Value::Object(numbers.map(|(k, v)| (k.clone(), v.clone())).collect());
    }
    let mut found = Found(Map::new());
    if let Some(fields) = state.as_object() {
        if let Some(item) = item_of(question_key, fields) {
            found.read(ITEM, item, 1);
        }
        for (name, value) in fields {
            if name != OWN_NUMBERS {
                found.read(&plain(name), value, 1);
            }
        }
    }
    Value::Object(found.0)
}

fn is_a_category(text: &str) -> bool {
    let letter = |c: char| c.is_ascii_lowercase() || c == '_' || c == '-';
    !text.is_empty() && text.len() <= LONGEST_CATEGORY && text.chars().all(letter)
}

fn places_in(text: &str) -> BTreeSet<u64> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 1 && word.chars().all(char::is_alphabetic))
        .take(MOST_WORDS)
        .map(|word| place_of(&word.to_lowercase()))
        .collect()
}

pub fn words_of<'a>(name: &str, texts: impl IntoIterator<Item = &'a str>) -> Map<String, Value> {
    let of_each: Vec<BTreeSet<u64>> = texts.into_iter().take(MOST_TEXTS).map(places_in).collect();
    let mut times: BTreeMap<u64, u32> = BTreeMap::new();
    for place in of_each.iter().flatten() {
        *times.entry(*place).or_default() += 1;
    }
    let share = |times: u32| rounded(f64::from(times) / of_each.len() as f64);
    times
        .into_iter()
        .map(|(place, times)| {
            (
                format!("{name}~{}", letters_for(place)),
                share(times).into(),
            )
        })
        .collect()
}

struct Found(Map<String, Value>);

fn plain(name: &str) -> String {
    axis_of(&name.replace('/', "."))
}

fn squashed(value: f64) -> f64 {
    value.signum() * value.abs().ln_1p()
}

fn place_of(word: &str) -> u64 {
    let hash = word.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    hash % WORD_PLACES
}

fn letters_for(mut place: u64) -> String {
    let mut letters = String::new();
    for _ in 0..2 {
        letters.push(char::from(b'a' + u8::try_from(place % 16).unwrap_or(0)));
        place /= 16;
    }
    letters
}

impl Found {
    fn put(&mut self, name: String, value: f64) {
        if value.is_finite() {
            self.0.insert(name, Value::from(value));
        }
    }

    fn put_words<'a>(&mut self, name: &str, texts: impl IntoIterator<Item = &'a str>) {
        if self.0.len() < MOST_BEFORE_WORDS {
            self.0.extend(words_of(name, texts));
        }
    }

    fn read(&mut self, name: &str, value: &Value, depth: usize) {
        match value {
            Value::Null => self.put(format!("{name}.missing"), 1.0),
            Value::Bool(yes) => self.put(name.to_owned(), f64::from(u8::from(*yes))),
            Value::Number(number) => {
                self.put(name.to_owned(), squashed(number.as_f64().unwrap_or(0.0)));
            }
            Value::String(text) => self.read_text(name, text),
            Value::Array(items) => {
                self.put(format!("{name}.count"), squashed(items.len() as f64));
                self.read_texts_of(name, items);
            }
            Value::Object(fields) => {
                self.put(format!("{name}.count"), squashed(fields.len() as f64));
                let numbered = fields.keys().all(|key| axis_of(key) != *key);
                if depth < DEEPEST && !numbered {
                    for (field, value) in fields {
                        self.read(&format!("{name}.{}", plain(field)), value, depth + 1);
                    }
                }
            }
        }
    }

    fn read_text(&mut self, name: &str, text: &str) {
        self.put(
            format!("{name}.chars"),
            squashed(text.chars().count() as f64),
        );
        if is_a_category(text) {
            self.put(format!("{name}={text}"), 1.0);
        } else {
            self.put_words(name, [text]);
        }
    }

    fn read_texts_of(&mut self, name: &str, items: &[Value]) {
        let mut texts: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for item in items.iter().take(MOST_TEXTS) {
            if let Some(text) = item.as_str() {
                texts.entry(name.to_owned()).or_default().push(text);
            }
            for (field, value) in item.as_object().into_iter().flatten() {
                if let Some(text) = value.as_str() {
                    let field = format!("{name}.{}", plain(field));
                    texts.entry(field).or_default().push(text);
                }
            }
        }
        for (name, texts) in texts {
            self.put_words(&name, texts);
        }
    }
}

fn item_of<'a>(question_key: &str, fields: &'a Map<String, Value>) -> Option<&'a Value> {
    let number = question_key.rsplit(|c: char| !c.is_ascii_digit()).next()?;
    if number.is_empty() {
        return None;
    }
    let is_it = |item: &&Value| match item.get("id") {
        Some(Value::String(id)) => id == number || id == question_key,
        Some(Value::Number(id)) => id.to_string() == number,
        _ => false,
    };
    fields.values().find_map(|value| match value {
        Value::Object(by_key) => by_key.get(number).or_else(|| by_key.get(question_key)),
        Value::Array(items) => items.iter().find(is_it).or_else(|| {
            let at: usize = number.parse().ok()?;
            items.get(at).filter(|item| item.get("id").is_none())
        }),
        _ => None,
    })
}
