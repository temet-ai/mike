use std::collections::{HashMap, HashSet};

use super::held::{HeldTag, is_held};
use super::select::{project_pool, revision};
use super::supply_tally::{Dropped, SupplyTally};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};

#[derive(Debug, Default, Clone, Copy)]
pub struct ClientHeld<'a> {
    pub ids: &'a [i64],
    pub versions: Option<&'a HashMap<i64, String>>,
    pub tags: &'a [HeldTag],
}

impl ClientHeld<'_> {
    fn holds(&self, lesson: &InjectableLesson) -> bool {
        if is_held(self.tags, lesson) {
            return true;
        }
        self.versions.map_or_else(
            || self.ids.contains(&lesson.id),
            |versions| versions.get(&lesson.id) == Some(&revision(lesson)),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveOut {
    Nothing,
    WithheldWithoutTopic,
    Withheld,
}

impl LeaveOut {
    fn covers(self, snapshot: &LessonSnapshot, lesson: &InjectableLesson) -> bool {
        match self {
            Self::Nothing => false,
            Self::WithheldWithoutTopic => {
                lesson.topic.is_none() && snapshot.withholds_content(lesson)
            }
            Self::Withheld => snapshot.withholds_content(lesson),
        }
    }
}

pub struct CandidateAsk<'a> {
    pub snapshot: &'a LessonSnapshot,
    pub session_id: &'a str,
    pub project_id: Option<i64>,
    pub client: ClientHeld<'a>,
    pub leave_out: LeaveOut,
    pub jev_earlier: bool,
}

pub fn candidates<'a>(ask: &CandidateAsk<'a>) -> (Vec<&'a InjectableLesson>, SupplyTally) {
    let mut tally = SupplyTally::default();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for lesson in project_pool(ask.snapshot, ask.project_id) {
        if own_copy_names_the_topic(ask, lesson) || !seen.insert(lesson.id) {
            continue;
        }
        tally.pool = tally.pool.saturating_add(1);
        match dropped(ask, lesson) {
            Some(filter) => tally.drop_one(filter),
            None => kept.push(lesson),
        }
    }
    (kept, tally)
}

fn own_copy_names_the_topic(ask: &CandidateAsk<'_>, lesson: &InjectableLesson) -> bool {
    lesson.topic.is_none()
        && ask.leave_out.covers(ask.snapshot, lesson)
        && ask
            .snapshot
            .for_project(ask.project_id)
            .iter()
            .any(|own| own.id == lesson.id && own.topic.is_some())
}

fn dropped(ask: &CandidateAsk<'_>, lesson: &InjectableLesson) -> Option<Dropped> {
    let holdings = ask.snapshot.relevance.holdings();
    if !lesson.route.is_injection() {
        Some(Dropped::NotInjection)
    } else if lesson.agent_id.is_some() {
        Some(Dropped::Agent)
    } else if lesson.recorded_by(ask.session_id) {
        Some(Dropped::Own)
    } else if ask.client.holds(lesson) || holdings.holds(ask.session_id, lesson.id, lesson.revision)
    {
        Some(Dropped::Held)
    } else if ask.leave_out.covers(ask.snapshot, lesson) {
        Some(Dropped::TopicWithheld)
    } else if ask.jev_earlier && crate::reminders::supply_floor::is_held(ask.session_id, lesson.id)
    {
        Some(Dropped::JevHeldEarlier)
    } else {
        None
    }
}
