use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::holdings::in_current_context;
use super::relevance::LessonRelevance;
use super::snapshot::InjectableLesson;
use crate::state_store::{MemoKind, MemoView, Read};

#[cfg(test)]
#[path = "supply_hold_tests.rs"]
mod supply_hold_tests;

pub const K_TURNS: u32 = 10;
pub const FADE_DEPTH: f64 = 0.5;
pub const FADE_RATE: f64 = 0.5;

const LEDGER: &str = "";

static LEDGERS: MemoView<Ledger> = MemoView::new(MemoKind::SupplyHold);
static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedBy {
    ForPrompt,
    Context,
    Proxy,
}

impl AskedBy {
    fn code(self) -> &'static str {
        match self {
            Self::ForPrompt => "for_prompt",
            Self::Context => "context",
            Self::Proxy => "proxy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Lesson(i64),
    Card(i64),
    CardLine(i64),
}

const CARD: &str = "card";

impl Item {
    fn key(self) -> String {
        match self {
            Self::Lesson(id) => format!("lesson:{id}"),
            Self::Card(id) => format!("{CARD}:{id}"),
            Self::CardLine(id) => format!("{CARD}_line:{id}"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub number: Option<i64>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supplied {
    pub mark: Mark,
    pub at: DateTime<Utc>,
    turn: u32,
    times: u32,
    #[serde(skip)]
    request: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Prompt {
    key: String,
    turn: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Ledger {
    turn: u32,
    prompts: BTreeMap<String, Prompt>,
    items: BTreeMap<String, Supplied>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Standing {
    Fresh,
    Held,
    Faded(f64),
}

impl Standing {
    pub fn factor(self) -> Option<f64> {
        match self {
            Self::Fresh => Some(1.0),
            Self::Held => None,
            Self::Faded(factor) => Some(factor),
        }
    }

    pub fn stricter(self, other: Self) -> Self {
        match (self.factor(), other.factor()) {
            (Some(one), Some(two)) if one <= two => self,
            (Some(_), _) => other,
            (None, _) => Self::Held,
        }
    }

    pub fn after(turns: u32) -> Self {
        match turns.checked_sub(K_TURNS) {
            None | Some(0) => Self::Held,
            Some(past) => Self::Faded(FADE_DEPTH.mul_add(-f64::from(past).powf(-FADE_RATE), 1.0)),
        }
    }
}

impl Ledger {
    fn ask(&mut self, by: AskedBy, key: &str) -> bool {
        let known = self.prompts.get(by.code());
        if known.is_some_and(|prompt| prompt.key == key) {
            return false;
        }
        let behind = known.map_or(0, |prompt| prompt.turn) < self.turn;
        let same_prompt = match by {
            AskedBy::Proxy => behind,
            AskedBy::ForPrompt | AskedBy::Context => self.other_client_asked(by, key),
        };
        if !same_prompt {
            self.turn = self.turn.saturating_add(1);
        }
        let prompt = Prompt {
            key: key.to_owned(),
            turn: self.turn,
        };
        self.prompts.insert(by.code().to_owned(), prompt);
        true
    }

    fn other_client_asked(&self, by: AskedBy, key: &str) -> bool {
        [AskedBy::ForPrompt, AskedBy::Context]
            .into_iter()
            .filter(|other| *other != by)
            .filter_map(|other| self.prompts.get(other.code()))
            .any(|prompt| prompt.key == key && prompt.turn == self.turn)
    }

    fn supply(&mut self, item: Item, mark: Mark, (times, request): (u32, Option<u64>)) {
        let supplied = Supplied {
            mark,
            at: Utc::now(),
            turn: self.turn,
            times,
            request,
        };
        self.items.insert(item.key(), supplied);
    }

    fn lesson(&self, session: &str, (id, revision): (i64, i32)) -> Option<&Supplied> {
        self.items
            .get(&Item::Lesson(id).key())
            .filter(|supplied| supplied.is_lesson(session, revision))
    }
}

impl Supplied {
    fn is_lesson(&self, session: &str, revision: i32) -> bool {
        self.mark.number == Some(i64::from(revision)) && in_current_context(session, self.at)
    }
}

fn change(session: &str, change: impl FnOnce(&mut Ledger) -> bool) {
    let _one_at_a_time = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let Read::Known(ledger) = LEDGERS.get(session, LEDGER) else {
        return;
    };
    let mut ledger = ledger.map(Arc::unwrap_or_clone).unwrap_or_default();
    if change(&mut ledger) {
        LEDGERS.put(session, LEDGER, ledger, None);
    }
}

pub fn asked(session: &str, by: AskedBy, key: &str) {
    if key.is_empty() {
        return;
    }
    change(session, |ledger| ledger.ask(by, key));
}

pub fn cards_supplied(session: &str, cards: &[(Item, Mark)], request: Option<u64>) {
    if cards.is_empty() {
        return;
    }
    change(session, |ledger| {
        for (item, mark) in cards {
            ledger.supply(*item, mark.clone(), (1, request));
        }
        true
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonNews {
    Supplied(Option<u64>),
    Offered,
    Seen,
}

impl LessonNews {
    fn request(self) -> Option<u64> {
        match self {
            Self::Supplied(request) => request,
            Self::Offered | Self::Seen => None,
        }
    }
}

pub fn note_lessons(session: &str, lessons: &[(i64, i32)], news: LessonNews) {
    if lessons.is_empty() {
        return;
    }
    change(session, |ledger| {
        let mut changed = false;
        for (id, revision) in lessons.iter().copied() {
            let times = ledger
                .lesson(session, (id, revision))
                .map(|supplied| supplied.times);
            let noted = match news {
                LessonNews::Supplied(_) => true,
                LessonNews::Offered => times.is_some(),
                LessonNews::Seen => times.is_none(),
            };
            if noted {
                let mark = Mark {
                    number: Some(i64::from(revision)),
                    text: None,
                };
                let times = times.unwrap_or(0).saturating_add(1);
                ledger.supply(Item::Lesson(id), mark, (times, news.request()));
                changed = true;
            }
        }
        changed
    });
}

pub fn forget_lessons(session: &str) {
    forget(session, |key, _| !key.starts_with(CARD));
}

pub fn abandon(session: &str, request: u64) {
    forget(session, |_, supplied| supplied.request == Some(request));
}

fn forget(session: &str, gone: impl Fn(&str, &Supplied) -> bool) {
    change(session, |ledger| {
        let before = ledger.items.len();
        ledger.items.retain(|key, supplied| !gone(key, supplied));
        ledger.items.len() != before
    });
}

#[derive(Debug, Clone)]
pub struct Supplies<'s> {
    session: &'s str,
    ledger: Read<Arc<Ledger>>,
}

pub fn supplies(session: &str) -> Supplies<'_> {
    Supplies {
        session,
        ledger: LEDGERS.get(session, LEDGER),
    }
}

impl Supplies<'_> {
    pub fn standing(&self, item: Item, is_new: impl FnOnce(&Supplied) -> bool) -> Standing {
        let Read::Known(ledger) = &self.ledger else {
            return Standing::Held;
        };
        let Some(ledger) = ledger else {
            return Standing::Fresh;
        };
        match ledger.items.get(&item.key()) {
            Some(supplied) if !is_new(supplied) => {
                Standing::after(ledger.turn.saturating_sub(supplied.turn))
            }
            _ => Standing::Fresh,
        }
    }

    pub fn knows_a_card(&self) -> bool {
        matches!(&self.ledger, Read::Known(Some(ledger))
            if ledger.items.keys().any(|key| key.starts_with(CARD)))
    }

    fn lesson(&self, lesson_id: i64) -> Option<&Supplied> {
        match &self.ledger {
            Read::Known(Some(ledger)) => ledger.items.get(&Item::Lesson(lesson_id).key()),
            Read::Known(None) | Read::Unknown => None,
        }
    }

    pub fn lesson_supplies(&self, lesson_id: i64) -> Option<i32> {
        self.lesson(lesson_id)
            .and_then(|supplied| i32::try_from(supplied.times).ok())
    }

    pub fn lesson_supplied_at(&self, lesson_id: i64) -> Option<DateTime<Utc>> {
        self.lesson(lesson_id).map(|supplied| supplied.at)
    }
}

impl LessonRelevance {
    pub fn standing(&self, supplies: &Supplies<'_>, lesson: &InjectableLesson) -> Standing {
        let (session, id, revision) = (supplies.session, lesson.id, lesson.revision);
        let standing = supplies.standing(Item::Lesson(id), |supplied| {
            !supplied.is_lesson(session, revision)
        });
        match standing {
            Standing::Fresh if self.holdings().holds(session, id, revision) => Standing::Held,
            standing => standing,
        }
    }
}
