use serde_json::{Map, Value};

use super::{MOST_TEXTS, MOST_WORDS, letters_for, rounded};

const SLOTS: usize = 256;
const SEED: u64 = 0xcbf2_9ce4_8422_2325;
const MULTIPLIER: u64 = 0x0100_0000_01b3;

fn hash(word: &str) -> u64 {
    word.to_lowercase().bytes().fold(SEED, |h, byte| {
        (h ^ u64::from(byte)).wrapping_mul(MULTIPLIER)
    })
}

fn followed_by(first: u64, second: u64) -> u64 {
    (first.rotate_left(23) ^ second).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

#[derive(Default)]
struct Window {
    last: Option<u64>,
    pair: Option<u64>,
}

impl Window {
    fn push(&mut self, word: u64, slots: &mut [[u64; SLOTS]; 3], mark: u64) {
        if let Some(pair) = self.pair {
            slots[2][(followed_by(pair, word) >> 56) as usize] |= mark;
        }
        self.pair = self.last.map(|last| followed_by(last, word));
        if let Some(pair) = self.pair {
            slots[1][(pair >> 56) as usize] |= mark;
        }
        self.last = Some(word);
    }
}

fn observe(slots: &mut [[u64; SLOTS]; 3], text: &str, mark: u64) {
    let mut window = Window::default();
    let mut words = 0;
    let mut phrase_words = 0;
    for token in text.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word = token.trim_end_matches(|c: char| !c.is_alphanumeric());
        if !word.chars().all(char::is_alphabetic) {
            window = Window::default();
        } else if !word.is_empty() && (word.len() > 1 || phrase_words < MOST_WORDS) {
            let id = hash(word);
            if word.len() > 1 {
                slots[0][(id & 255) as usize] |= mark;
                words += 1;
            }
            if phrase_words < MOST_WORDS {
                window.push(id, slots, mark);
                phrase_words += 1;
            }
            if words == MOST_WORDS {
                break;
            }
        }
        if token.ends_with(['.', '?', '!', ';', '\n', '\r']) {
            window = Window::default();
        }
    }
}

pub(super) fn collect<'a>(
    name: &str,
    texts: impl IntoIterator<Item = &'a str>,
    singles: &mut Map<String, Value>,
    phrases: &mut Map<String, Value>,
) {
    let mut slots = [[0_u64; SLOTS]; 3];
    let mut count = 0;
    for text in texts.into_iter().take(MOST_TEXTS) {
        observe(&mut slots, text, 1_u64 << count);
        count += 1;
    }
    for (prefix, row) in ["", "ng2.", "ng3."].into_iter().zip(slots) {
        let destination = if prefix.is_empty() {
            &mut *singles
        } else {
            &mut *phrases
        };
        for (place, bits) in row.iter().enumerate().filter(|(_, bits)| **bits != 0) {
            let key = format!("{prefix}{name}~{}", letters_for(place as u64));
            let share = rounded(f64::from(bits.count_ones()) / f64::from(count));
            destination.insert(key, share.into());
        }
    }
}
