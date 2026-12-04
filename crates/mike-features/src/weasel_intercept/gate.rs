use std::collections::VecDeque;

use bytes::Bytes;
use serde_json::Value;

use super::frames::Frame;
use super::scanner::{DeltaScanner, Hit};
use super::stitch::{self, StitchPoint};
use crate::extract::response::extract_text_delta;

pub struct Cut {
    pub word: String,
    pub text: String,
    pub kept: String,
    pub kept_frame: Option<Bytes>,
}

pub enum Admit {
    Forward(Vec<Bytes>),
    Cut(Cut),
}

struct Held {
    raw: Bytes,
    chars: usize,
    bytes: usize,
}

pub struct StreamGate {
    words: DeltaScanner,
    held_text: VecDeque<Held>,
    held_chars: usize,
    held_bytes: usize,
    open_block: Option<u64>,
    forwarded_blocks: u64,
}

impl StreamGate {
    pub fn new(forbidden_words: &[String]) -> Self {
        Self {
            words: DeltaScanner::new(forbidden_words),
            held_text: VecDeque::new(),
            held_chars: 0,
            held_bytes: 0,
            open_block: None,
            forwarded_blocks: 0,
        }
    }

    pub fn admit(&mut self, frame: Frame) -> Admit {
        match frame.event.as_str() {
            "message_start" => self.on_message_start(frame),
            "content_block_start" => self.on_block_start(frame),
            "content_block_delta" => self.on_block_delta(frame),
            "content_block_stop" => self.on_block_stop(frame),
            _ => self.pass(frame.raw),
        }
    }

    pub fn finish(&mut self) -> Vec<Bytes> {
        self.release_all()
    }

    pub fn stitch_point(&self) -> StitchPoint {
        StitchPoint {
            open_block: self.open_block,
            next_index: self.forwarded_blocks,
        }
    }

    fn on_message_start(&mut self, frame: Frame) -> Admit {
        self.words.reset();
        self.pass(frame.raw)
    }

    fn on_block_start(&mut self, frame: Frame) -> Admit {
        let index = parse(&frame.data).as_ref().and_then(index_of);
        if let Some(index) = index {
            self.open_block = Some(index);
            self.forwarded_blocks = self.forwarded_blocks.max(index + 1);
        }
        self.pass(frame.raw)
    }

    fn on_block_delta(&mut self, frame: Frame) -> Admit {
        let Some(json) = parse(&frame.data) else {
            return self.pass(frame.raw);
        };
        if json.pointer("/delta/type").and_then(Value::as_str) != Some("text_delta") {
            return self.pass(frame.raw);
        }
        let Some(text) = extract_text_delta(&json) else {
            return self.pass(frame.raw);
        };
        if let Some(hit) = self.words.push(&text) {
            return Admit::Cut(self.cut_at_word(hit, text.len()));
        }
        self.hold_text(Held {
            raw: frame.raw,
            chars: text.chars().count(),
            bytes: text.len(),
        })
    }

    fn cut_at_word(&mut self, hit: Hit, chunk_bytes: usize) -> Cut {
        let text = self.words.text().to_owned();
        let unsent = text.len().saturating_sub(self.held_bytes + chunk_bytes);
        self.release_all();
        let kept = text.get(..hit.start).unwrap_or_default().to_owned();
        let kept_frame = match (self.open_block, kept.get(unsent..)) {
            (Some(index), Some(tail)) if !tail.is_empty() => {
                Some(stitch::text_delta_frame(index, tail))
            }
            _ => None,
        };
        Cut {
            word: hit.word,
            text,
            kept,
            kept_frame,
        }
    }

    fn on_block_stop(&mut self, frame: Frame) -> Admit {
        let index = parse(&frame.data).as_ref().and_then(index_of);
        if self.open_block == index {
            self.open_block = None;
        }
        self.pass(frame.raw)
    }

    fn hold_text(&mut self, held: Held) -> Admit {
        self.held_chars += held.chars;
        self.held_bytes += held.bytes;
        self.held_text.push_back(held);
        let keep = self.words.hold_chars();
        let mut released = Vec::new();
        while let Some(front) = self.held_text.front() {
            if self.held_chars - front.chars < keep {
                break;
            }
            if let Some(front) = self.held_text.pop_front() {
                self.held_chars -= front.chars;
                self.held_bytes -= front.bytes;
                released.push(front.raw);
            }
        }
        Admit::Forward(released)
    }

    fn pass(&mut self, raw: Bytes) -> Admit {
        let mut frames = self.release_all();
        frames.push(raw);
        Admit::Forward(frames)
    }

    fn release_all(&mut self) -> Vec<Bytes> {
        self.held_chars = 0;
        self.held_bytes = 0;
        self.held_text.drain(..).map(|held| held.raw).collect()
    }
}

fn parse(data: &str) -> Option<Value> {
    serde_json::from_str(data).ok()
}

fn index_of(json: &Value) -> Option<u64> {
    json.get("index").and_then(Value::as_u64)
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
