use serde_json::Value;
use tokenizers::Tokenizer;

use super::text::{Ask, Facts, MARK, Text, shared_text, text_of};

const CHARS_PER_TEN_TOKENS: [usize; 5] = [33, 27, 21, 15, 10];
const MANY_OPTIONS: usize = 30;
const SMALLEST_BLOCK: usize = 8;

pub struct Shaper {
    pub tokenizer: Tokenizer,
    pub mark: u32,
    pub start: u32,
    pub end: u32,
    pub tokens: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shaped {
    pub ids: Vec<u32>,
    pub marks: Vec<u32>,
    pub marked: Vec<String>,
    pub facts: Option<Value>,
    pub most: usize,
}

impl Shaper {
    pub fn new(tokenizer: &[u8], tokens: usize, (start, end): (u32, u32)) -> Result<Self, String> {
        let tokenizer = Tokenizer::from_bytes(tokenizer).map_err(|e| e.to_string())?;
        let mark = tokenizer
            .token_to_id(MARK)
            .ok_or("its tokenizer has no mark for an option")?;
        Ok(Self {
            tokenizer,
            mark,
            start,
            end,
            tokens,
        })
    }

    fn block(&self, text: &str) -> Vec<u32> {
        let encoded = self.tokenizer.encode_fast(text, false);
        let inside = encoded.map_or_else(|_| Vec::new(), |encoded| encoded.get_ids().to_vec());
        let ends = |id: u32| std::iter::once(id);
        ends(self.start)
            .chain(inside)
            .chain(ends(self.end))
            .collect()
    }

    fn within(&self, most: usize, text: impl Fn(usize) -> String) -> Vec<u32> {
        let mut ids = Vec::new();
        for share in CHARS_PER_TEN_TOKENS {
            ids = self.block(&text(most * share / 10));
            if ids.len() <= most {
                return ids;
            }
        }
        ids.truncate(most.saturating_sub(1));
        ids.push(self.end);
        ids
    }

    pub fn shape(&self, state: &Facts, ask: &Ask, of: usize) -> Shaped {
        let many = ask.options.len() > MANY_OPTIONS;
        let most = if many { 2 * self.tokens } else { self.tokens };
        let of_a_part = if many { most * 15 / 16 } else { most * 3 / 4 };
        let mut marked = Vec::new();
        let mut facts = None;
        let mut ids = Vec::new();
        for share in CHARS_PER_TEN_TOKENS {
            let (text, options) = text_of(state, ask, most * share / 10, of);
            marked = options;
            let (text, room) = match text {
                Text::Whole(text) => (text, most),
                Text::Part { facts: shared, own } => {
                    facts = Some(shared);
                    (own, of_a_part)
                }
            };
            ids = self.block(&text);
            if ids.len() <= room {
                break;
            }
        }
        let room = if facts.is_some() { of_a_part } else { most };
        if ids.len() > room {
            ids.truncate(room - 1);
            ids.push(self.end);
        }
        let marks = (0..).zip(&ids).filter(|(_, id)| **id == self.mark);
        Shaped {
            marks: marks.map(|(at, _)| at).collect(),
            ids,
            marked,
            facts,
            most,
        }
    }

    pub fn shared(&self, facts: &Value, most: usize, parts: &[usize]) -> Vec<u32> {
        let all: usize = parts.iter().sum();
        let largest = parts.iter().max().copied().unwrap_or(0);
        let room = most.saturating_sub(all).max(most / 4);
        let room = room.min(most.saturating_sub(largest));
        if room <= SMALLEST_BLOCK {
            return Vec::new();
        }
        self.within(room, |chars| shared_text(facts, chars))
    }
}
