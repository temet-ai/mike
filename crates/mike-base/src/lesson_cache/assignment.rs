use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state_store::{MemoKind, MemoView, Read};

const ON_ITS_WAY_MINUTES: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub attempt: Uuid,
    pub chance: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum SentBy {
    #[default]
    NoDecision,
    Unclear,
    Decision(Assignment),
}

impl SentBy {
    pub fn assignment(self) -> Option<Assignment> {
        match self {
            Self::Decision(assignment) => Some(assignment),
            Self::NoDecision | Self::Unclear => None,
        }
    }

    pub fn chance(self) -> Option<f64> {
        match self {
            Self::NoDecision => Some(1.0),
            Self::Unclear => None,
            Self::Decision(assignment) => Some(assignment.chance),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Slot {
    #[serde(default)]
    known: Option<Assignment>,
    at: DateTime<Utc>,
    taken: bool,
    chosen_again: bool,
}

impl Slot {
    fn of(assignment: Assignment, now: DateTime<Utc>) -> Self {
        Self {
            known: Some(assignment),
            at: now,
            taken: false,
            chosen_again: false,
        }
    }

    fn nobodys(now: DateTime<Utc>) -> Self {
        Self {
            known: None,
            at: now,
            taken: false,
            chosen_again: false,
        }
    }

    fn on_its_way(&self, now: DateTime<Utc>) -> bool {
        !self.taken && now - self.at < Duration::minutes(ON_ITS_WAY_MINUTES)
    }

    fn given(&self) -> Option<Assignment> {
        self.known.filter(|_| !self.taken && !self.chosen_again)
    }
}

fn assigned_over(held: Option<Slot>, new: Assignment, now: DateTime<Utc>) -> Slot {
    match held.filter(|slot| slot.on_its_way(now)) {
        Some(slot) if slot.known.map(|known| known.attempt) != Some(new.attempt) => {
            Slot::nobodys(now)
        }
        _ => Slot::of(new, now),
    }
}

fn chosen_over(held: Slot, now: DateTime<Utc>) -> Option<Slot> {
    held.on_its_way(now).then_some(Slot {
        chosen_again: true,
        ..held
    })
}

static SLOTS: MemoView<Slot> = MemoView::new(MemoKind::LessonAssignment);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn held(session: &str, lesson_id: i64) -> Read<Slot> {
    SLOTS.get(session, &lesson_id.to_string()).map(|slot| *slot)
}

fn put(session: &str, lesson_id: i64, slot: Slot) {
    SLOTS.put(session, &lesson_id.to_string(), slot, None);
}

pub fn assign(session: &str, sent: &[(i64, Assignment)]) {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Utc::now();
    for (lesson_id, assignment) in sent {
        let slot = match held(session, *lesson_id) {
            Read::Known(held) => assigned_over(held, *assignment, now),
            Read::Unknown => Slot::nobodys(now),
        };
        put(session, *lesson_id, slot);
    }
}

pub fn take(session: &str, lesson_id: i64) -> SentBy {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let slot = match held(session, lesson_id) {
        Read::Known(Some(slot)) => slot,
        Read::Known(None) => return SentBy::NoDecision,
        Read::Unknown => return SentBy::Unclear,
    };
    let given = slot.given().map_or(SentBy::Unclear, SentBy::Decision);
    if !slot.taken {
        put(
            session,
            lesson_id,
            Slot {
                taken: true,
                ..slot
            },
        );
    }
    given
}

pub(super) fn chosen_again(session: &str, lesson_ids: impl IntoIterator<Item = i64>) {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Utc::now();
    for lesson_id in lesson_ids {
        let Some(slot) = held(session, lesson_id).known().flatten() else {
            continue;
        };
        match chosen_over(slot, now) {
            Some(slot) => put(session, lesson_id, slot),
            None => SLOTS.delete(session, &lesson_id.to_string()),
        }
    }
}

#[cfg(test)]
#[path = "assignment_tests.rs"]
mod tests;
