use std::collections::HashSet;

use sha2::{Digest, Sha256};

use super::{Assessment, Because, Broken, Item, OpenedAgain, SETTLED_AT, Source};
use crate::steerer::checklist_point::{
    self, Checklist, Criterion, MAX_CRITERIA, NOT_DONE_AT, SoFar, Status, brief, is_rule,
    stands_every_turn,
};
use crate::steerer::verdict::{ChecklistItem, SteererVerdict};

const BROKEN_EARLY_AT: f64 = 0.8;

pub struct Opening<'a> {
    pub input: i64,
    pub rubric: &'a str,
    pub corrected_by: Option<i64>,
    pub newest_ask: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub input: i64,
    pub turn_id: Option<i64>,
    pub request_id: i64,
    pub source: Source,
    pub earlier_part: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    pub key: String,
    pub status: Status,
    pub probability: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Shown {
    pub requests: HashSet<String>,
    pub tools: HashSet<String>,
}

pub struct Writing<'a> {
    pub shown: &'a Shown,
    pub may_add: bool,
    pub keep_text: bool,
}

pub fn key_of(text: &str, words: Option<&str>) -> String {
    let mut hash = Sha256::new();
    for part in [text, words.unwrap_or_default()] {
        hash.update(part.len().to_le_bytes());
        hash.update(part.as_bytes());
    }
    hex::encode(hash.finalize())
}

fn key_for(criterion: &Criterion) -> String {
    key_of(&criterion.text, criterion.context.as_deref())
}

fn new_item(key: String, text: &str, words: Option<&str>, inferred: bool) -> Item {
    Item {
        key,
        text: brief(text),
        words: words.map(brief),
        inferred,
        listed: true,
        settled: false,
        status: None,
        probability: None,
        turn_id: None,
        request_id: None,
        source: None,
        opened_again: None,
        broken: None,
    }
}

fn can_settle(text: &str) -> bool {
    !is_rule(text) && !stands_every_turn(text)
}

fn plain(text: &str) -> String {
    let text = text.trim();
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let text = match text[digits..].strip_prefix(". ") {
        Some(rest) if digits > 0 => rest,
        _ => text,
    };
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ").trim_end_matches('.').to_owned()
}

fn written_status(status: &str) -> Status {
    match status {
        "done" => Status::Done,
        "partial" => Status::OpenStated,
        _ => Status::Missing,
    }
}

impl Shown {
    pub fn cited_in(&self, evidence: &str) -> bool {
        let names_a_request = evidence.to_lowercase().contains("req");
        evidence
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| {
                self.tools.contains(word) || (names_a_request && self.requests.contains(word))
            })
    }
}

impl Assessment {
    pub fn open(&mut self, criteria: &[Criterion], opening: &Opening<'_>) {
        self.written = None;
        self.list(criteria);
        let corrected = opening
            .corrected_by
            .is_some_and(|ask| self.through_ask_id.is_none_or(|seen| ask > seen));
        let because = if self.version == 0 {
            None
        } else if self.rubric != opening.rubric {
            Some(Because::Rubric)
        } else {
            corrected.then_some(Because::OperatorCorrection)
        };
        for item in &mut self.items {
            if item.opened_again.is_some_and(|o| o.input != opening.input) {
                item.opened_again = None;
            }
            if let Some(because) = because.filter(|_| item.settled) {
                item.settled = false;
                item.opened_again = Some(OpenedAgain {
                    because,
                    input: opening.input,
                });
            }
        }
        self.rubric = opening.rubric.to_owned();
        self.through_ask_id = self.through_ask_id.max(opening.newest_ask);
    }

    fn list(&mut self, criteria: &[Criterion]) {
        if criteria.is_empty() {
            return;
        }
        let mut known = std::mem::take(&mut self.items);
        for criterion in criteria.iter().take(MAX_CRITERIA) {
            let key = key_for(criterion);
            if self.items.iter().any(|item| item.key == key) {
                continue;
            }
            let item = match known.iter().position(|item| item.key == key) {
                Some(at) => Item {
                    listed: true,
                    text: brief(&criterion.text),
                    words: criterion.context.as_deref().map(brief),
                    inferred: criterion.inferred,
                    ..known.remove(at)
                },
                None => new_item(
                    key,
                    &criterion.text,
                    criterion.context.as_deref(),
                    criterion.inferred,
                ),
            };
            self.items.push(item);
        }
        let room = MAX_CRITERIA - self.items.len();
        known.sort_by_key(|item| std::cmp::Reverse((!item.settled, item.request_id)));
        known.truncate(room);
        self.items.extend(known.into_iter().map(|item| Item {
            listed: false,
            ..item
        }));
    }

    pub fn to_ask(&self, criteria: &[Criterion]) -> Vec<Criterion> {
        self.open_items()
            .filter(|item| !item.text.is_empty())
            .map(|item| {
                let listed = criteria.iter().find(|c| key_for(c) == item.key);
                Criterion {
                    text: listed.map_or_else(|| item.text.clone(), |c| c.text.clone()),
                    inferred: item.inferred,
                    context: listed.map_or_else(|| item.words.clone(), |c| c.context.clone()),
                    so_far: (self.version > 0 && item.status.is_some() && !item.is_rule()).then(
                        || SoFar {
                            status: item.status,
                            turn_id: item.turn_id,
                            opened_again: item.opened_again.map(|o| o.because.as_str()),
                        },
                    ),
                }
            })
            .collect()
    }

    pub fn answered_to(&self, checklist: &Checklist) -> Vec<Answered> {
        self.open_items()
            .filter(|item| !item.text.is_empty())
            .zip(&checklist.items)
            .map(|(item, answer)| Answered {
                key: item.key.clone(),
                status: answer.status,
                probability: answer.probability,
            })
            .collect()
    }

    pub fn answer(&mut self, answers: &[Answered], seen: &Seen) {
        for answer in answers {
            if let Some(item) = self.items.iter_mut().find(|item| item.key == answer.key) {
                item.take(answer.status, Some(answer.probability), seen);
                item.settled = answer.status == Status::Done
                    && item.status == Some(Status::Done)
                    && answer.probability >= SETTLED_AT
                    && can_settle(&item.text);
            }
        }
    }

    pub fn write(&mut self, verdict: &SteererVerdict, seen: &Seen, writing: &Writing<'_>) {
        for line in &verdict.checklist {
            let status = written_status(&line.status);
            let at = self.written_item(line).or_else(|| {
                (writing.may_add && !line.criterion.trim().is_empty())
                    .then(|| self.add(line, writing.keep_text))
                    .flatten()
            });
            let Some(item) = at.and_then(|at| self.items.get_mut(at)) else {
                continue;
            };
            if item.settled {
                continue;
            }
            item.take(status, None, seen);
            item.settled = status == Status::Done
                && item.status == Some(Status::Done)
                && writing.shown.cited_in(&line.evidence)
                && can_settle(&line.criterion);
        }
    }

    fn written_item(&self, line: &ChecklistItem) -> Option<usize> {
        let key = key_of(&line.criterion, None);
        let text = plain(&line.criterion);
        self.items.iter().position(|item| {
            item.key == key || (!item.text.is_empty() && plain(&item.text) == text)
        })
    }

    fn add(&mut self, line: &ChecklistItem, keep_text: bool) -> Option<usize> {
        if self.items.len() >= MAX_CRITERIA && !self.make_room() {
            self.not_added += 1;
            return None;
        }
        let key = key_of(&line.criterion, None);
        let mut item = new_item(key, &line.criterion, None, false);
        if !keep_text {
            item.text = String::new();
        }
        self.items.push(item);
        Some(self.items.len() - 1)
    }

    fn make_room(&mut self) -> bool {
        let droppable = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.open())
            .min_by_key(|(_, item)| (item.listed, item.request_id));
        let Some((at, _)) = droppable else {
            return false;
        };
        self.items.remove(at);
        true
    }

    pub fn checklist(&self, criteria: &[Criterion], claims_finished: f64) -> Checklist {
        let items = criteria
            .iter()
            .filter_map(|criterion| {
                let key = key_for(criterion);
                let item = self.items.iter().find(|item| item.key == key)?;
                Some(checklist_point::Item {
                    criterion: criterion.text.clone(),
                    inferred: criterion.inferred,
                    rule: criterion.is_rule(),
                    status: item.status?,
                    probability: item.probability.unwrap_or(1.0),
                })
            })
            .collect();
        Checklist {
            items,
            claims_finished,
        }
    }
}

fn counts_early(status: Status, probability: Option<f64>) -> bool {
    match status {
        Status::Done => true,
        Status::Broken => probability.unwrap_or(1.0) >= BROKEN_EARLY_AT,
        _ => false,
    }
}

impl Item {
    fn take(&mut self, status: Status, probability: Option<f64>, seen: &Seen) {
        if seen.earlier_part && !counts_early(status, probability) {
            return;
        }
        let broken = self.broken.filter(|b| b.input == seen.input);
        if let Some(broken) = broken.filter(|_| status == Status::NotShownBroken) {
            self.status = Some(Status::Broken);
            self.probability = Some(broken.probability);
            return;
        }
        self.status = Some(status);
        self.probability = probability;
        self.turn_id = seen.turn_id;
        self.request_id = Some(seen.request_id);
        self.source = Some(seen.source);
        let probability = probability.unwrap_or(1.0);
        self.broken = (status == Status::Broken && probability >= NOT_DONE_AT).then_some(Broken {
            input: seen.input,
            probability,
        });
    }
}
