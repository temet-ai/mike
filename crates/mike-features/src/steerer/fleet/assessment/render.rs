use super::{Assessment, Because, Item};
use crate::steerer::checklist_point::Status;

pub const BLOCK_CHARS: usize = 8_000;
pub const BLOCK_HEADING: &str = "Assessment so far";
const COUNT_RESERVE: usize = 40;

struct Block {
    text: String,
    used: usize,
}

impl Block {
    fn push(&mut self, line: &str) {
        self.used += line.chars().count() + 1;
        self.text.push_str(line);
        self.text.push('\n');
    }

    fn push_if_it_fits(&mut self, line: &str) -> bool {
        let fits = self.used + line.chars().count() + 1 + COUNT_RESERVE <= BLOCK_CHARS;
        if fits {
            self.push(line);
        }
        fits
    }
}

fn because(reason: Because) -> &'static str {
    match reason {
        Because::OperatorCorrection => "the operator corrected",
        Because::Rubric => "new rules",
    }
}

fn open_lines(number: usize, item: &Item) -> String {
    let inferred = if item.inferred { "[inferred] " } else { "" };
    let status = item.status.map_or("not judged yet", Status::as_str);
    let mut line = format!("{number}. {inferred}{}\n   so far {status}", item.text);
    if let (Some(turn), Some(request)) = (item.turn_id, item.request_id) {
        line.push_str(&format!(", turn {turn}, req {request}"));
    }
    if let Some(again) = item.opened_again {
        line.push_str(&format!("; opened again: {}", because(again.because)));
    }
    line
}

impl Assessment {
    pub fn block(&self) -> String {
        let shown: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| item.listed && !item.text.is_empty())
            .collect();
        let (settled, open): (Vec<&Item>, Vec<&Item>) =
            shown.into_iter().partition(|item| item.settled);
        let mut block = Block {
            text: String::new(),
            used: 0,
        };
        block.push(&format!(
            "{BLOCK_HEADING} (version {}). Open:",
            self.version
        ));
        for (at, item) in open.iter().enumerate() {
            block.push(&open_lines(at + 1, item));
        }
        for (at, item) in open.iter().enumerate() {
            if let Some(words) = &item.words {
                block.push_if_it_fits(&format!("Their words for {}: \"{words}\"", at + 1));
            }
        }
        let mut left = settled.len();
        if left > 0 && block.push_if_it_fits("Settled, not to be judged again:") {
            for item in &settled {
                if !block.push_if_it_fits(&format!("- {}", item.text)) {
                    break;
                }
                left -= 1;
            }
        }
        if left > 0 {
            block.push(&format!("({left} more settled)"));
        }
        block.text.trim_end().to_owned()
    }
}
