use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::shape::{Shaped, Shaper};
use super::text::{Ask, Facts, axis_name};
use crate::llm::decisions::ours::prompt::by_stored_order;
use crate::llm::decisions::{DecisionRequest, Question, learning::axis_of};

const MOST_PARTS: usize = 4;
const ANY: &str = "any";

#[derive(Debug, Deserialize)]
struct Told {
    name: String,
    questions: Vec<String>,
    answers: BTreeMap<String, Vec<String>>,
    dynamic: BTreeSet<String>,
    worded: BTreeSet<String>,
    #[serde(default)]
    same: BTreeMap<String, String>,
    tokens: usize,
    start: u32,
    end: u32,
}

pub struct Reader {
    told: Told,
    places: HashMap<String, u32>,
    shaper: Shaper,
}

pub struct Asked {
    pub key: String,
    pub question: u32,
    pub answers: Vec<String>,
}

pub struct Part {
    pub ids: Vec<u32>,
    pub marks: Vec<u32>,
    pub asked: Vec<Asked>,
}

pub struct Page {
    pub shared: Vec<u32>,
    pub parts: Vec<Part>,
}

struct Read<'a> {
    shaped: Shaped,
    asked: Vec<&'a Known<'a>>,
}

#[derive(PartialEq)]
struct Sees<'a> {
    item: Option<&'a str>,
    options: &'a [(String, String)],
    wording: Option<&'a str>,
}

struct Known<'a> {
    key: &'a str,
    question: &'a Question,
    axis: String,
    name: String,
    options: Vec<(String, String)>,
}

fn instructions(question: &Question) -> &str {
    match question {
        Question::Noul { instructions, .. }
        | Question::Choice { instructions, .. }
        | Question::Score { instructions, .. } => instructions,
    }
}

fn offered(question: &Question) -> Vec<(String, String)> {
    match question {
        Question::Noul { criteria, .. } => vec![
            ("yes".to_owned(), criteria.yes.clone()),
            ("no".to_owned(), criteria.no.clone()),
        ],
        Question::Choice { criteria, .. } => {
            let mut options: Vec<_> = criteria.clone().into_iter().collect();
            options.sort_by(|(a, _), (b, _)| by_stored_order(a, b));
            options
        }
        Question::Score { criteria, .. } => {
            let levels = criteria.iter().enumerate();
            levels
                .map(|(at, means)| (at.to_string(), means.clone()))
                .collect()
        }
    }
}

fn item_of(key: &str) -> Option<&str> {
    key.split('_')
        .find(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

impl Reader {
    pub fn new(told: &[u8], tokenizer: &[u8]) -> Result<Self, String> {
        let told: Told = serde_json::from_slice(told).map_err(|e| e.to_string())?;
        let shaper = Shaper::new(tokenizer, told.tokens, (told.start, told.end))?;
        let places = (0..).zip(&told.questions).map(|(at, q)| (q.clone(), at));
        Ok(Self {
            places: places.collect(),
            shaper,
            told,
        })
    }

    pub fn name(&self) -> &str {
        &self.told.name
    }

    fn known<'a>(&self, point: &str, key: &'a str, question: &'a Question) -> Known<'a> {
        let axis = axis_name(&axis_of(key));
        let name = format!("{point}/{axis}");
        let name = self.told.same.get(&name).cloned().unwrap_or(name);
        let offered = offered(question);
        let learned = self.told.answers.get(&name).is_some_and(|answers| {
            self.told.dynamic.contains(&name)
                || offered.iter().all(|(key, _)| answers.contains(key))
        });
        let (name, options) = if !learned {
            (ANY.to_owned(), offered)
        } else if self.told.dynamic.contains(&name) {
            (name, offered)
        } else {
            (name, Vec::new())
        };
        Known {
            key,
            question,
            axis,
            name,
            options,
        }
    }

    pub fn pages(&self, point: &str, request: &DecisionRequest) -> Vec<Page> {
        let known: Vec<Known> = request
            .questions
            .iter()
            .map(|(key, question)| self.known(point, key, question))
            .collect();
        let facts = Facts::of(&request.state);
        let mut reads = self.reads(&facts, &known, 1);
        let parts = reads.iter().filter(|read| read.shaped.facts.is_some());
        let parts = parts.count();
        if parts > 1 {
            reads = self.reads(&facts, &known, parts.min(MOST_PARTS));
        }
        let mut pages = Vec::new();
        while let Some(first) = reads.pop() {
            let Some(facts) = first.shaped.facts.clone() else {
                let parts = vec![self.part(first)];
                pages.push(Page {
                    shared: Vec::new(),
                    parts,
                });
                continue;
            };
            let same = |read: &Read| {
                read.shaped.facts.as_ref() == Some(&facts) && read.shaped.most == first.shaped.most
            };
            let (mut group, rest): (Vec<_>, Vec<_>) = reads.into_iter().partition(same);
            reads = rest;
            group.push(first);
            pages.extend(self.packed(&facts, group));
        }
        pages
    }

    fn packed(&self, facts: &Value, mut group: Vec<Read>) -> Vec<Page> {
        let most = group
            .first()
            .map_or(self.told.tokens, |read| read.shaped.most);
        let sizes: Vec<usize> = group.iter().map(|read| read.shaped.ids.len()).collect();
        let least = self.shaper.shared(facts, most, &sizes).len();
        group.sort_by_key(|read| std::cmp::Reverse(read.shaped.ids.len()));
        let mut pages: Vec<(usize, Vec<Part>)> = Vec::new();
        for read in group {
            let size = read.shaped.ids.len();
            let part = self.part(read);
            match pages
                .iter_mut()
                .find(|(used, _)| used + size + least <= most)
            {
                Some((used, parts)) => {
                    *used += size;
                    parts.push(part);
                }
                None => pages.push((size, vec![part])),
            }
        }
        let fullest = pages.iter().map(|(used, _)| *used).max().unwrap_or(0);
        let shared = self.shaper.shared(facts, most, &[fullest]);
        pages
            .into_iter()
            .map(|(_, parts)| Page {
                shared: shared.clone(),
                parts,
            })
            .collect()
    }

    fn part(&self, read: Read) -> Part {
        let every_mark = read.shaped.marks.len() == read.shaped.marked.len();
        let marked: &[String] = if every_mark { &read.shaped.marked } else { &[] };
        let asked = read.asked.iter().filter_map(|one| self.asked(one, marked));
        Part {
            asked: asked.collect(),
            ids: read.shaped.ids,
            marks: read.shaped.marks,
        }
    }

    fn reads<'a>(&self, facts: &Facts, known: &'a [Known<'a>], of: usize) -> Vec<Read<'a>> {
        let mut reads: Vec<(Sees<'a>, Read<'a>)> = Vec::new();
        for one in known {
            let sees = self.sees(one, known);
            if let Some((_, read)) = reads.iter_mut().find(|(other, _)| *other == sees) {
                read.asked.push(one);
                continue;
            }
            let ask = Ask {
                axis: &one.axis,
                instructions: instructions(one.question),
                options: sees.options,
                with_question: sees.wording.is_some(),
            };
            let read = Read {
                shaped: self.shaper.shape(facts, &ask, of),
                asked: vec![one],
            };
            reads.push((sees, read));
        }
        reads.into_iter().map(|(_, read)| read).collect()
    }

    fn sees<'a>(&self, one: &'a Known<'a>, known: &'a [Known<'a>]) -> Sees<'a> {
        let unlearned = one.name == ANY;
        let beside = known.iter().find(|other| {
            let marked = !other.options.is_empty() && other.name != ANY;
            marked && item_of(other.key) == item_of(one.key)
        });
        let item = one.axis.contains('*').then(|| item_of(one.key)).flatten();
        Sees {
            item,
            options: match beside {
                Some(other) if !unlearned => &other.options,
                _ => &one.options,
            },
            wording: (unlearned || self.told.worded.contains(&one.name)).then_some(one.key),
        }
    }

    fn asked(&self, one: &Known, marked: &[String]) -> Option<Asked> {
        let answers = if one.options.is_empty() {
            self.told.answers.get(&one.name)?.clone()
        } else if marked.len() == one.options.len() {
            marked.to_vec()
        } else {
            return None;
        };
        Some(Asked {
            key: one.key.to_owned(),
            question: *self.places.get(&one.name)?,
            answers,
        })
    }
}

impl Asked {
    pub fn reply(&self, question: &Question, scores: &[f32]) -> Option<Value> {
        let shares: Option<Vec<(String, f64)>> = offered(question)
            .into_iter()
            .map(|(answer, _)| {
                let at = self.answers.iter().position(|known| *known == answer)?;
                Some((answer, f64::from(*scores.get(at)?)))
            })
            .collect();
        let shares = shares?;
        let all: f64 = shares.iter().map(|(_, share)| share).sum();
        if !all.is_normal() || all < 0.0 {
            return None;
        }
        if let Question::Noul { .. } = question {
            return Some(json!({ "noul": shares.first()?.1 / all }));
        }
        let shares = shares
            .into_iter()
            .map(|(key, share)| (key, json!(share / all)));
        Some(json!({ "probabilities": shares.collect::<Map<String, Value>>() }))
    }
}
