use std::collections::{HashMap, HashSet};

use super::audience::reads_rules_file;
use super::held::{HeldTag, is_held};
use super::select::{project_pool, revision};
use super::supply_tally::{Dropped, SupplyTally};
use crate::lesson_cache::supply_hold::{self, Standing, Supplies};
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
    CoveredShared,
    Withheld,
}

impl LeaveOut {
    fn covers(self, snapshot: &LessonSnapshot, lesson: &InjectableLesson) -> bool {
        match self {
            Self::Nothing => false,
            Self::CoveredShared => snapshot.shared_is_covered(lesson),
            Self::Withheld => {
                snapshot.withholds_content(lesson) || snapshot.shared_is_covered(lesson)
            }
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
    let supplies = supply_hold::supplies(ask.session_id);
    let mut tally = SupplyTally::default();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    let present = newer_present(ask.snapshot, (ask.session_id, ask.project_id), |lesson| {
        held(ask, &supplies, lesson)
    });
    for lesson in project_pool(ask.snapshot, ask.project_id) {
        if !seen.insert(lesson.id) {
            continue;
        }
        tally.pool = tally.pool.saturating_add(1);
        let repeats_one_present = ask.snapshot.repeats_one_of(lesson.id, &present);
        let dropped = dropped(ask, &supplies, lesson)
            .or_else(|| repeats_one_present.then_some(Dropped::Held));
        match dropped {
            Some(filter) => tally.drop_one(filter),
            None => kept.push(lesson),
        }
    }
    (kept, tally)
}

pub(super) fn newer_present(
    snapshot: &LessonSnapshot,
    (session, project_id): (&str, Option<i64>),
    held: impl Fn(&InjectableLesson) -> bool,
) -> HashSet<i64> {
    if snapshot.repeats.is_empty() {
        return HashSet::new();
    }
    let newer: HashSet<i64> = snapshot.repeats.values().flatten().copied().collect();
    let reads_rules = reads_rules_file(session);
    project_pool(snapshot, project_id)
        .filter(|lesson| newer.contains(&lesson.id))
        .filter(|lesson| (reads_rules && !lesson.route.is_injection()) || held(lesson))
        .map(|lesson| lesson.id)
        .collect()
}

fn held(ask: &CandidateAsk<'_>, supplies: &Supplies<'_>, lesson: &InjectableLesson) -> bool {
    match ask.snapshot.relevance.standing(supplies, lesson) {
        Standing::Held => true,
        Standing::Faded(_) => false,
        Standing::Fresh => ask.client.holds(lesson),
    }
}

fn dropped(
    ask: &CandidateAsk<'_>,
    supplies: &Supplies<'_>,
    lesson: &InjectableLesson,
) -> Option<Dropped> {
    if !lesson.route.is_injection() {
        Some(Dropped::NotInjection)
    } else if lesson.agent_id.is_some() {
        Some(Dropped::Agent)
    } else if lesson.recorded_by(ask.session_id) {
        Some(Dropped::Own)
    } else if held(ask, supplies, lesson) {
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
