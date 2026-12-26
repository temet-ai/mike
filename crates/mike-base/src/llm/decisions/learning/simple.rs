use std::collections::BTreeMap;

use serde::Serialize;

use super::case::{Case, Inputs, Named};

const CUTS: usize = 15;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SimpleRule {
    Always {
        answer: String,
    },
    TheOptionWithTheHighest {
        name: String,
    },
    TheOptionWithTheLowest {
        name: String,
    },
    From {
        name: String,
        at: f64,
        below: String,
        otherwise: String,
    },
}

fn value(named: &Named, name: &str) -> f64 {
    named.get(name).copied().unwrap_or(0.0)
}

fn furthest(options: &BTreeMap<String, Named>, name: &str, sign: f64) -> Option<String> {
    options
        .iter()
        .rev()
        .max_by(|(_, one), (_, other)| {
            (sign * value(one, name)).total_cmp(&(sign * value(other, name)))
        })
        .map(|(option, _)| option.clone())
}

impl SimpleRule {
    pub fn answer(&self, inputs: &Inputs) -> Option<String> {
        match (self, inputs) {
            (Self::Always { answer }, _) => Some(answer.clone()),
            (Self::TheOptionWithTheHighest { name }, Inputs::PerOption(options)) => {
                furthest(options, name, 1.0)
            }
            (Self::TheOptionWithTheLowest { name }, Inputs::PerOption(options)) => {
                furthest(options, name, -1.0)
            }
            (
                Self::From {
                    name,
                    at,
                    below,
                    otherwise,
                },
                Inputs::Plain(named),
            ) => Some(if value(named, name) < *at {
                below.clone()
            } else {
                otherwise.clone()
            }),
            _ => None,
        }
    }

    pub fn right(&self, cases: &[&Case]) -> usize {
        cases
            .iter()
            .filter(|case| self.answer(&case.inputs).as_ref() == Some(&case.target))
            .count()
    }
}

fn commonest<'a>(targets: impl Iterator<Item = &'a String>) -> Option<(String, usize)> {
    let mut counts: BTreeMap<&String, usize> = BTreeMap::new();
    for target in targets {
        *counts.entry(target).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(answer, count)| (answer.clone(), count))
}

pub fn commonest_answer(cases: &[&Case]) -> Option<SimpleRule> {
    commonest(cases.iter().map(|case| &case.target))
        .map(|(answer, _)| SimpleRule::Always { answer })
}

fn names(cases: &[&Case]) -> std::collections::BTreeSet<String> {
    cases
        .iter()
        .flat_map(|case| match &case.inputs {
            Inputs::Plain(named) => named.keys().cloned().collect::<Vec<_>>(),
            Inputs::PerOption(options) => options
                .values()
                .flat_map(|named| named.keys().cloned())
                .collect(),
        })
        .collect()
}

fn cut_rules(cases: &[&Case], name: &str) -> Vec<(usize, SimpleRule)> {
    let mut sorted: Vec<(f64, &String)> = cases
        .iter()
        .filter_map(|case| match &case.inputs {
            Inputs::Plain(named) => Some((value(named, name), &case.target)),
            Inputs::PerOption(_) => None,
        })
        .collect();
    sorted.sort_by(|one, other| one.0.total_cmp(&other.0));
    (1..=CUTS)
        .filter_map(|cut| {
            let at = sorted.get(cut * sorted.len() / (CUTS + 1))?.0;
            let below = sorted.partition_point(|(value, _)| *value < at);
            let (low, high) = sorted.split_at(below);
            let (below, below_right) = commonest(low.iter().map(|(_, target)| *target))?;
            let (otherwise, right) = commonest(high.iter().map(|(_, target)| *target))?;
            let rule = SimpleRule::From {
                name: name.to_owned(),
                at,
                below,
                otherwise,
            };
            Some((below_right + right, rule))
        })
        .collect()
}

pub fn best_simple_rule(cases: &[&Case]) -> Option<SimpleRule> {
    let ranked = cases.iter().any(|case| case.inputs.is_ranked());
    let of_names = names(cases).into_iter().flat_map(|name| {
        if !ranked {
            return cut_rules(cases, &name);
        }
        let both = [
            SimpleRule::TheOptionWithTheHighest { name: name.clone() },
            SimpleRule::TheOptionWithTheLowest { name },
        ];
        both.map(|rule| (rule.right(cases), rule)).to_vec()
    });
    commonest_answer(cases)
        .map(|rule| (rule.right(cases), rule))
        .into_iter()
        .chain(of_names)
        .fold(
            None,
            |best: Option<(usize, SimpleRule)>, found| match best {
                Some(best) if best.0 >= found.0 => Some(best),
                _ => Some(found),
            },
        )
        .map(|(_, rule)| rule)
}
