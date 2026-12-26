use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::holdings::in_current_context;
use super::relevance::LessonRelevance;
use super::snapshot::InjectableLesson;
use crate::state_store::{MemoKind, MemoView, Read};
use crate::wire::manifest::sha256_hex;

mod copied;
#[cfg(test)]
#[path = "supply_hold_tests.rs"]
mod supply_hold_tests;

pub use copied::{
    History, first_request_is_read, history_is_read, history_of, note_history, start_from,
};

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

impl Mark {
    fn revision(revision: i32) -> Self {
        Self {
            number: Some(i64::from(revision)),
            text: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supplied {
    pub mark: Mark,
    pub at: DateTime<Utc>,
    turn: u32,
    times: u32,
    #[serde(default)]
    copied: bool,
    #[serde(default)]
    by_proxy: bool,
    #[serde(skip)]
    request: Option<u64>,
    #[serde(skip)]
    before: Option<Box<Supplied>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Prompt {
    key: String,
    words: String,
    turn: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Ledger {
    turn: u32,
    prompts: BTreeMap<String, Prompt>,
    items: BTreeMap<String, Supplied>,
    #[serde(default)]
    history_read: bool,
    #[serde(default)]
    first_request_read: bool,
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
    fn ask(&mut self, by: AskedBy, key: String, words: String) -> bool {
        let own = self.prompts.get(by.code());
        let own_turn = own.map_or(0, |prompt| prompt.turn);
        let same_key = own.is_some_and(|prompt| prompt.key == key);
        let is_proxy = by == AskedBy::Proxy;
        if same_key && (is_proxy || (own_turn == self.turn && !self.was_sent())) {
            return false;
        }
        let same_prompt = own_turn < self.turn && (is_proxy || self.others_have(by, &words));
        if !same_prompt {
            self.turn = self.turn.saturating_add(1);
        }
        let prompt = Prompt {
            key,
            words,
            turn: self.turn,
        };
        self.prompts.insert(by.code().to_owned(), prompt);
        true
    }

    fn was_sent(&self) -> bool {
        self.prompts
            .get(AskedBy::Proxy.code())
            .is_some_and(|prompt| prompt.turn == self.turn)
    }

    fn others_have(&self, by: AskedBy, words: &str) -> bool {
        self.prompts
            .iter()
            .filter(|(code, prompt)| *code != by.code() && prompt.turn == self.turn)
            .any(|(_, prompt)| prompt.words == words)
    }

    fn supply(&mut self, item: Item, mark: Mark, (times, request): (u32, Option<u64>)) {
        let before = self.items.remove(&item.key());
        let supplied = Supplied {
            mark,
            at: Utc::now(),
            turn: self.turn,
            times,
            copied: false,
            by_proxy: request.is_some(),
            request,
            before: request.and_then(|request| before?.outside(request)),
        };
        self.items.insert(item.key(), supplied);
    }

    fn note_lesson(&mut self, session: &str, lesson: (i64, i32), news: LessonNews) -> bool {
        let (item, revision) = (Item::Lesson(lesson.0), lesson.1);
        let known = self
            .items
            .get_mut(&item.key())
            .filter(|supplied| supplied.is_lesson(session, revision));
        let times = match (news, known) {
            (LessonNews::Seen, Some(supplied)) if supplied.copied => return false,
            (LessonNews::Seen, Some(supplied)) => {
                let was_offer = !supplied.was_given();
                supplied.times = supplied.times.max(1);
                return was_offer;
            }
            (LessonNews::Offered, None) => 0,
            (LessonNews::Offered, Some(supplied)) if !supplied.was_given() => 0,
            (_, supplied) => supplied
                .map_or(0, |supplied| supplied.times)
                .saturating_add(1),
        };
        self.supply(item, Mark::revision(revision), (times, news.request()));
        true
    }
}

impl Supplied {
    fn outside(mut self, request: u64) -> Option<Box<Self>> {
        if self.request == Some(request) {
            return self.before;
        }
        self.before = None;
        Some(Box::new(self))
    }

    fn was_given(&self) -> bool {
        self.copied || self.was_supplied()
    }

    fn was_supplied(&self) -> bool {
        self.times > 0
    }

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

pub fn asked(session: &str, by: AskedBy, prompt: &str) {
    if prompt.trim().is_empty() {
        return;
    }
    let words = words_of(prompt);
    change(session, |ledger| ledger.ask(by, words.clone(), words));
}

pub fn sent(session: &str, key: &str, prompt: &str) {
    let (key, words) = (key.to_owned(), words_of(prompt));
    change(session, |ledger| ledger.ask(AskedBy::Proxy, key, words));
}

fn words_of(prompt: &str) -> String {
    let words: Vec<&str> = prompt.split_whitespace().collect();
    sha256_hex(words.join(" ").as_bytes())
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
            changed |= ledger.note_lesson(session, (id, revision), news);
        }
        changed
    });
}

pub fn forget_lessons(session: &str) {
    forget(session, |key, _| !key.starts_with(CARD));
}

pub fn abandon(session: &str, request: u64) {
    change(session, |ledger| {
        let of_request = |supplied: &Supplied| supplied.request == Some(request);
        if !ledger.items.values().any(of_request) {
            return false;
        }
        ledger.items = std::mem::take(&mut ledger.items)
            .into_iter()
            .filter_map(|(key, supplied)| Some((key, *supplied.outside(request)?)))
            .collect();
        true
    });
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
            Some(supplied) if supplied.was_given() && !is_new(supplied) => {
                Standing::after(ledger.turn.saturating_sub(supplied.turn))
            }
            _ => Standing::Fresh,
        }
    }

    pub fn holds_lesson(&self, lesson_id: i64, revision: i32) -> bool {
        self.lesson_standing(lesson_id, revision) == Standing::Held
    }

    fn lesson_standing(&self, lesson_id: i64, revision: i32) -> Standing {
        self.standing(Item::Lesson(lesson_id), |supplied| {
            !supplied.is_lesson(self.session, revision)
        })
    }

    pub fn knows_a_card(&self) -> bool {
        matches!(&self.ledger, Read::Known(Some(ledger))
            if ledger.items.keys().any(|key| key.starts_with(CARD)))
    }

    fn lesson(&self, lesson_id: i64) -> Option<&Supplied> {
        match &self.ledger {
            Read::Known(Some(ledger)) => ledger
                .items
                .get(&Item::Lesson(lesson_id).key())
                .filter(|supplied| supplied.was_supplied()),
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
        match supplies.lesson_standing(id, revision) {
            Standing::Fresh if self.holdings().holds(session, id, revision) => Standing::Held,
            standing => standing,
        }
    }
}
