use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};

use super::candidates::sweep_kept_back;
use super::draws::sweep_draws;
use super::moment::Vocabulary;
use super::obligation::{self, Checkable};
use super::past_requests::link_past_decisions;
use super::questions::{NAMES, PHRASE, Questions};
use super::settle::{self, Receipt, Window};
use super::store::{Calls, Due, Mentions, Span, Written};
use crate::llm::decisions::trace;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SETTLE_MINUTES: i64 = 30;
pub const BATCH: i64 = 400;
pub const BATCHES: usize = 5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settled {
    pub looked_at: usize,
    pub written: usize,
    pub settled: usize,
    pub confirmed: u64,
    pub draws: u64,
    pub past_linked: u64,
    pub kept_back: u64,
}

impl Settled {
    fn add(&mut self, other: Self) {
        self.looked_at += other.looked_at;
        self.written += other.written;
        self.settled += other.settled;
    }
}

pub async fn sweep(persist: &PersistHandle, now: DateTime<Utc>) -> Result<Settled, PersistError> {
    persist.lessons().keep_legacy_draws(now).await?;
    let stored = persist.lessons().verdicts_to_confirm().await?;
    let mut total = Settled {
        confirmed: trace::confirm(persist, &stored).await?,
        ..Settled::default()
    };
    let known = persist.lessons().vocabulary().await?;
    for _ in 0..BATCHES {
        let due = due(persist, now, None).await?;
        let batch = settle_due(persist, &due, &known, now).await?;
        total.add(batch);
        if (batch.looked_at as i64) < BATCH {
            break;
        }
    }
    total.draws = sweep_draws(persist, &known, now).await?;
    total.past_linked = link_past_decisions(persist, now).await?;
    total.kept_back = sweep_kept_back(persist, &known, now).await?;
    Ok(total)
}

pub async fn settle_items(
    persist: &PersistHandle,
    items: &[i64],
    now: DateTime<Utc>,
) -> Result<Settled, PersistError> {
    if items.is_empty() {
        return Ok(Settled::default());
    }
    let due = due(persist, now, Some(items)).await?;
    if due.is_empty() {
        return Ok(Settled::default());
    }
    let known = persist.lessons().vocabulary().await?;
    settle_due(persist, &due, &known, now).await
}

async fn due(
    persist: &PersistHandle,
    now: DateTime<Utc>,
    only: Option<&[i64]>,
) -> Result<Vec<Due>, PersistError> {
    persist
        .lessons()
        .receipts_due(BATCH, now - Duration::minutes(SETTLE_MINUTES), only)
        .await
}

pub(super) fn read_texts<'a>(
    texts: impl Iterator<Item = &'a str>,
    known: &Vocabulary,
) -> HashMap<String, Checkable> {
    let mut read: HashMap<String, Checkable> = HashMap::new();
    for text in texts {
        if !read.contains_key(text) {
            read.insert(text.to_owned(), obligation::read(text, known));
        }
    }
    read
}

fn checkables(due: &[Due], known: &Vocabulary) -> HashMap<String, Checkable> {
    let lessons = due.iter().filter(|item| item.item_kind == "lesson");
    read_texts(lessons.map(|item| item.item_text.as_str()), known)
}

fn questions(due: &[Due], checkables: &HashMap<String, Checkable>) -> Questions {
    let mut asked = Questions::default();
    for item in due.iter().filter(|item| item.closed) {
        if let Some(checkable) = checkables.get(&item.item_text) {
            asked.lesson(item.item_id, checkable, PHRASE);
        }
        if let Some(slug) = item.slug.as_deref().filter(|_| item.item_kind == "card") {
            asked.card(item.item_id, slug);
        }
    }
    asked.unique()
}

fn window(due: &Due, mentions: &Mentions, checkable: Option<&Checkable>, calls: Calls) -> Window {
    let phrases = checkable
        .into_iter()
        .flat_map(|checkable| &checkable.obligations)
        .map(|obligation| obligation.action.phrase())
        .chain(due.slug.clone());
    Window {
        turn_id: due.turn_id,
        exposed_at: due.exposed_at,
        unfinished_requests: due.unfinished,
        calls: calls.seen,
        earlier_in_turn: calls.earlier_in_turn,
        named_by_prompt: phrases
            .filter(|phrase| mentions.of(due.item_id, PHRASE, phrase) == Some(true))
            .collect(),
        moment_seen: checkable
            .and_then(|checkable| checkable.moment.as_ref())
            .and_then(|moment| mentions.of(due.item_id, moment.kind(), &moment.seen_by())),
        names_seen: checkable
            .and_then(Checkable::names_pattern)
            .and_then(|names| mentions.of(due.item_id, NAMES, &names)),
        proven: calls.proven,
    }
}

async fn settle_due(
    persist: &PersistHandle,
    due: &[Due],
    known: &Vocabulary,
    now: DateTime<Utc>,
) -> Result<Settled, PersistError> {
    if due.is_empty() {
        return Ok(Settled::default());
    }
    let lessons = persist.lessons();
    let checkables = checkables(due, known);
    let asked = questions(due, &checkables);
    let spans: Vec<Span<'_>> = due.iter().map(Due::span).collect();
    let mut calls = lessons.receipt_calls(&spans, &asked.calls).await?;
    let mentions = lessons.receipt_mentions(&spans, &asked.mentions).await?;
    let recalled = recalled_topics(persist, due).await?;
    let receipts: Vec<Receipt> = due
        .iter()
        .map(|item| {
            let checkable = checkables.get(&item.item_text);
            let found = calls.remove(&item.item_id).unwrap_or_default();
            let window = window(item, &mentions, checkable, found);
            receipt(item, checkable, &window, recalled.contains(&item.item_id))
                .beside_the_operator(item.hand_verdict.as_deref())
        })
        .collect();
    let written: Vec<Written<'_>> = due
        .iter()
        .zip(&receipts)
        .map(|(due, receipt)| Written { due, receipt })
        .collect();
    let verdicts = lessons.write_receipts(&written, now).await?;
    Ok(Settled {
        looked_at: due.len(),
        written: verdicts.len(),
        settled: verdicts.iter().flatten().count(),
        ..Settled::default()
    })
}

fn receipt(item: &Due, checkable: Option<&Checkable>, window: &Window, recalled: bool) -> Receipt {
    if !item.closed {
        return settle::never_closed(&item.item_kind, window);
    }
    match (item.item_kind.as_str(), checkable, item.slug.as_deref()) {
        ("lesson", Some(checkable), _) => settle::lesson(checkable, window),
        ("card", _, Some(slug)) => settle::card(slug, window),
        ("topic", ..) => settle::topic(recalled, window),
        (kind, ..) => settle::nothing_to_check(kind, window),
    }
}

async fn recalled_topics(
    persist: &PersistHandle,
    due: &[Due],
) -> Result<HashSet<i64>, PersistError> {
    let (items, last_turns): (Vec<i64>, Vec<i64>) = due
        .iter()
        .filter(|item| item.item_kind == "topic" && item.closed)
        .map(|item| {
            let last = item.turns.iter().copied().max().unwrap_or(item.turn_id);
            (item.item_id, last)
        })
        .unzip();
    let recalls = persist.lessons().topic_recalls(&items, &last_turns).await?;
    Ok(recalls
        .into_iter()
        .filter(|(_, recall)| recall.came)
        .map(|(item, _)| item)
        .collect())
}
