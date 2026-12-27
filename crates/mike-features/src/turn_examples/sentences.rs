use std::sync::LazyLock;

use regex::Regex;

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a sentence {text:?}: {e}"),
    }
}

static AN_END: LazyLock<Regex> = LazyLock::new(|| pattern(r#"[.!?]["')\]*_`]*\s+"#));
static AN_ITEM: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:[-*+]|\d+[.)])\s"));

const FENCE: &str = "```";

pub fn plain(text: &str) -> String {
    let text = text
        .to_lowercase()
        .replace('’', "'")
        .replace(['`', '*', '_'], "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn split(block: &str) -> Vec<String> {
    let mut from = 0;
    let ends = AN_END.find_iter(block).map(|end| end.end());
    ends.chain([block.len()])
        .map(|to| {
            let sentence = plain(&block[from..to]);
            from = to;
            sentence
        })
        .filter(|sentence| !sentence.is_empty())
        .collect()
}

#[derive(Default)]
struct Reading {
    sentences: Vec<String>,
    block: String,
    lead: String,
    is_an_item: bool,
    is_fenced: bool,
}

impl Reading {
    fn end_the_block(&mut self, leads: bool) {
        let own = split(&std::mem::take(&mut self.block));
        if own.is_empty() {
            return;
        }
        if self.is_an_item {
            let lead = &self.lead;
            let whole = own.iter().map(|one| plain(&format!("{lead} {one}")));
            self.sentences.extend(whole);
            return;
        }
        let last = own.last().filter(|one| leads || one.ends_with([':', '?']));
        self.lead = last.cloned().unwrap_or_default();
        self.sentences.extend(own);
    }

    fn take(&mut self, line: &str) {
        if line.starts_with(FENCE) {
            self.is_fenced = !self.is_fenced;
        }
        if self.is_fenced || line.starts_with(FENCE) || line.starts_with('>') {
            self.end_the_block(false);
            return;
        }
        let is_a_heading = line.starts_with(['#', '|']);
        let is_an_item = AN_ITEM.is_match(line);
        if line.is_empty() || is_a_heading || is_an_item {
            self.end_the_block(false);
            self.is_an_item = is_an_item;
        }
        self.block.push(' ');
        self.block.push_str(&AN_ITEM.replace(line, ""));
        if is_a_heading {
            self.end_the_block(true);
        }
    }
}

pub fn sentences(text: &str) -> Vec<String> {
    let mut reading = Reading::default();
    for line in text.lines() {
        reading.take(line.trim());
    }
    reading.end_the_block(false);
    reading.sentences
}

#[cfg(test)]
#[path = "sentences_tests.rs"]
mod tests;
