use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::cuts::{
    APPLIED, BESIDE, FAMILIES_TO_SEE_HARM, Is, Proof, Scored, USE_KNOWN, USED, family,
};
use super::examples::Example;
use super::measure::Interval;
use super::resample::{by_sums, ratio};
use crate::lesson_cache::selection_model::{Keep, KeepBar};

const FAMILIES_OF_EACH: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Compared {
    pub kept: f64,
    pub today: f64,
    pub difference: Interval,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KeepCheck {
    pub proof: Proof,
    pub from: Option<f64>,
    pub drawn_families: usize,
    pub drawn_families_wanted: usize,
    pub sent_families: usize,
    pub sent_families_wanted: usize,
    pub applied: Option<Compared>,
    pub beside_text: Option<Compared>,
    pub helped: Option<Compared>,
    pub drawn_families_of_known_use: usize,
    pub sent_families_of_known_use: usize,
    pub used_when_drawn: Option<f64>,
    pub used_today: Option<f64>,
    pub bar: Option<KeepBar>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KeptCheck {
    pub keep: Option<Keep>,
    pub families: usize,
    pub applied: Option<Interval>,
    pub beside_text: Option<Interval>,
    pub helped: Option<Interval>,
    pub applies_less: bool,
    pub helps_less: bool,
    pub costs_more: bool,
}

type Rows<'r, 'a> = Vec<&'r Scored<'a>>;

#[derive(Clone, Copy)]
struct Share {
    is: Is,
    known: Is,
    size: fn(&Example) -> f64,
}

const SETTLED: Is = |example| example.said.applied.is_some();
const THAT_APPLIED: Share = Share {
    is: APPLIED,
    known: SETTLED,
    size: |_| 1.0,
};
const TEXT_BESIDE: Share = Share {
    is: BESIDE,
    known: SETTLED,
    size: |example| example.inputs.chars.max(1).into(),
};
const THAT_HELPED: Share = Share {
    is: USED,
    known: USE_KNOWN,
    size: |_| 1.0,
};
const THAT_WERE_USED: Share = Share {
    is: USED,
    known: |example| example.said.used.is_some(),
    size: |_| 1.0,
};

impl Share {
    fn parts(self, example: &Example) -> [f64; 2] {
        let size = example.weight_of_use() * (self.size)(example);
        [self.is, self.known].map(|is| if is(example) { size } else { 0.0 })
    }

    fn of(self, rows: &[&Scored<'_>]) -> Option<f64> {
        let sum = |is: Is| -> f64 {
            rows.iter()
                .map(|row| row.example)
                .filter(|example| is(example))
                .map(|example| example.weight_of_use() * (self.size)(example))
                .sum()
        };
        let known = sum(self.known);
        (known > 0.0).then(|| sum(self.is) / known)
    }
}

fn that_reached_a_session<'r, 'a>(rows: &'r [Scored<'a>]) -> Rows<'r, 'a> {
    rows.iter()
        .filter(|row| row.example.reached_the_session())
        .collect()
}

fn families(rows: &[&Scored<'_>]) -> usize {
    let found: HashSet<i64> = rows.iter().map(|row| family(row)).collect();
    found.len()
}

fn settled<'r, 'a>(rows: &[&'r Scored<'a>], is: impl Fn(&Scored<'_>) -> bool) -> Rows<'r, 'a> {
    rows.iter()
        .copied()
        .filter(|row| SETTLED(row.example) && is(row))
        .collect()
}

fn reaches(row: &Scored<'_>, from: f64) -> bool {
    row.decided && row.applicable >= from
}

fn drawn_from<'r, 'a>(rows: &[&'r Scored<'a>], from: f64) -> Rows<'r, 'a> {
    settled(rows, |row| row.example.was_drawn() && reaches(row, from))
}

fn sent_today<'r, 'a>(rows: &[&'r Scored<'a>]) -> Rows<'r, 'a> {
    settled(rows, |row| !row.example.was_drawn())
}

pub fn lowest_keep(rows: &[Scored<'_>]) -> Option<f64> {
    let rows = that_reached_a_session(rows);
    let today = THAT_APPLIED.of(&sent_today(&rows))?;
    let mut drawn: Vec<f64> = drawn_from(&rows, 0.0)
        .iter()
        .map(|row| row.applicable)
        .collect();
    drawn.sort_by(f64::total_cmp);
    drawn.into_iter().find(|from| {
        THAT_APPLIED
            .of(&drawn_from(&rows, *from))
            .is_some_and(|applied| applied >= today)
    })
}

fn families_known(rows: &[&Scored<'_>], share: Share) -> usize {
    let known: Vec<&Scored<'_>> = rows
        .iter()
        .copied()
        .filter(|row| (share.known)(row.example))
        .collect();
    families(&known)
}

fn compared(rows: &[&Scored<'_>], from: f64, share: Share) -> Option<Compared> {
    let kept = share.of(&drawn_from(rows, from))?;
    let today = share.of(&sent_today(rows))?;
    let [difference] = by_sums(
        rows,
        |row| family(row),
        |row| {
            let [part, whole] = share.parts(row.example);
            if !SETTLED(row.example) {
                [0.0; 4]
            } else if !row.example.was_drawn() {
                [0.0, 0.0, part, whole]
            } else if reaches(row, from) {
                [part, whole, 0.0, 0.0]
            } else {
                [0.0; 4]
            }
        },
        |[kept, of_kept, sent, of_sent]| {
            let difference = ratio(*kept, *of_kept).zip(ratio(*sent, *of_sent));
            [difference.map(|(kept, today)| kept - today)]
        },
    );
    let difference = difference?;
    let of_each = (
        families_known(&drawn_from(rows, from), share),
        families_known(&sent_today(rows), share),
    );
    Some(Compared {
        kept,
        today,
        difference: difference.no_narrower_than_between((kept, of_each.0), (today, of_each.1)),
    })
}

fn weight_of_uses(rows: &[&Scored<'_>]) -> f64 {
    rows.iter().map(|row| row.example.weight_of_use()).sum()
}

fn reader_sends(rows: &[&Scored<'_>], from: f64, is: Is) -> f64 {
    let there = settled(rows, |row| reaches(row, from) && is(row.example));
    let all = weight_of_uses(&there);
    if all > 0.0 {
        weight_of_uses(&settled(&there, |row| row.example.was_chosen())) / all
    } else {
        1.0
    }
}

pub fn check_keep(rows: &[Scored<'_>], from: Option<f64>) -> KeepCheck {
    let rows = that_reached_a_session(rows);
    let drawn = from.map(|from| drawn_from(&rows, from)).unwrap_or_default();
    let sent = sent_today(&rows);
    let compare = |share| compared(&rows, from?, share);
    let (applied, beside_text) = (compare(THAT_APPLIED), compare(TEXT_BESIDE));
    let helped = compare(THAT_HELPED);
    let of_known_use = (
        families_known(&drawn, THAT_HELPED),
        families_known(&sent, THAT_HELPED),
    );
    let (drawn_families, sent_families) = (families(&drawn), families(&sent));
    let proof = match (from, applied, beside_text) {
        (None, _, _) => Proof::NoCut,
        _ if drawn_families < FAMILIES_OF_EACH => Proof::TooFewDrawnFamilies,
        _ if sent_families < FAMILIES_OF_EACH => Proof::TooFewFamiliesToday,
        (_, Some(applied), _) if applied.difference.low < 0.0 => Proof::NoBetterThanToday,
        (_, Some(_), Some(text)) if text.difference.high > 0.0 => Proof::CostsMoreThanToday,
        (_, Some(_), Some(_)) => proof_of_help(helped, of_known_use),
        _ => Proof::NoBetterThanToday,
    };
    KeepCheck {
        proof,
        from,
        drawn_families,
        drawn_families_wanted: FAMILIES_OF_EACH,
        sent_families,
        sent_families_wanted: FAMILIES_OF_EACH,
        applied,
        beside_text,
        helped,
        drawn_families_of_known_use: of_known_use.0,
        sent_families_of_known_use: of_known_use.1,
        used_when_drawn: THAT_WERE_USED.of(&drawn),
        used_today: THAT_WERE_USED.of(&sent),
        bar: from
            .zip(applied)
            .zip(beside_text)
            .map(|((from, applied), text)| KeepBar {
                helped: helped.map_or(0.0, |helped| helped.today),
                applied: applied.today,
                beside_text: text.today,
                reader_sends_applied: reader_sends(&rows, from, APPLIED),
                reader_sends_beside: reader_sends(&rows, from, BESIDE),
            }),
    }
}

fn proof_of_help(helped: Option<Compared>, (drawn, sent): (usize, usize)) -> Proof {
    match helped {
        _ if drawn.min(sent) < FAMILIES_OF_EACH => Proof::TooFewFamiliesOfKnownUse,
        Some(helped) if helped.difference.low >= 0.0 && helped.kept > 0.0 => Proof::Proven,
        _ => Proof::HelpsLessThanToday,
    }
}

impl KeepCheck {
    pub fn proven(&self) -> Option<Keep> {
        let is_proven = self.proof == Proof::Proven;
        let (from, bar) = self.from.zip(self.bar).filter(|_| is_proven)?;
        Some(Keep { from, bar })
    }
}

pub fn check_kept(rows: &[Scored<'_>], keep: Option<Keep>) -> KeptCheck {
    let rows = that_reached_a_session(rows);
    let kept = keep
        .map(|keep| {
            settled(&rows, |row| {
                !row.example.was_drawn() && reaches(row, keep.from)
            })
        })
        .unwrap_or_default();
    let families = families(&kept);
    let [applied, beside_text, helped] = by_sums(
        &kept,
        |row| family(row),
        |row| {
            let [applied, of_applied] = THAT_APPLIED.parts(row.example);
            let [beside, of_text] = TEXT_BESIDE.parts(row.example);
            let [helped, of_known] = THAT_HELPED.parts(row.example);
            [applied, of_applied, beside, of_text, helped, of_known]
        },
        |[applied, of_applied, beside, of_text, helped, of_known]| {
            [
                ratio(*applied, *of_applied),
                ratio(*beside, *of_text),
                ratio(*helped, *of_known),
            ]
        },
    )
    .map(|share| share.map(|share| share.no_narrower_than(families)));
    let is_seen = families >= FAMILIES_TO_SEE_HARM;
    let bar = keep.map(|keep| keep.bar).filter(|_| is_seen);
    KeptCheck {
        keep,
        families,
        applied,
        beside_text,
        helped,
        helps_less: bar
            .zip(helped)
            .filter(|_| families_known(&kept, THAT_HELPED) >= FAMILIES_TO_SEE_HARM)
            .is_some_and(|(bar, helped)| helped.high < bar.helped),
        applies_less: bar
            .zip(applied)
            .is_some_and(|(bar, applied)| applied.high < bar.applied),
        costs_more: bar
            .zip(beside_text)
            .is_some_and(|(bar, text)| text.low > bar.beside_text),
    }
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;
