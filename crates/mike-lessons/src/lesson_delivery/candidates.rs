use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};

use super::audience::reads_rules_file;
use super::held::{HeldTag, is_held};
use super::said::Said;
use super::select::{project_pool, revision};
use super::supply_tally::{Dropped, SupplyTally};
use super::worked_example::{Known, Now, WorkedExample, is_worked_example};
use crate::lesson_cache::relevance::{MOST_BYTES, Selection};
use crate::lesson_cache::scores::remember_choice;
use crate::lesson_cache::situation::Placed;
use crate::lesson_cache::supply_hold::{self, Standing, Supplies};
use crate::lesson_cache::{Ask, Choice, Considered, LeftAt};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::reminders::supply_floor::decided;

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
    pub placed_versions: Option<&'a HashMap<i64, String>>,
    pub leave_out: LeaveOut,
    pub jev_earlier: bool,
    pub query: &'a str,
    pub now: Now<'a>,
}

pub struct Offers<'a> {
    pub lessons: Vec<&'a InjectableLesson>,
    pub example: Option<&'a InjectableLesson>,
    pub tally: SupplyTally,
}

pub fn candidates<'a>(ask: &CandidateAsk<'a>) -> Offers<'a> {
    let supplies = supply_hold::supplies(ask.session_id);
    let said = Said::of(ask.now.prompt);
    let mut tally = SupplyTally::default();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    let mut examples = Vec::new();
    let present = newer_present(ask.snapshot, (ask.session_id, ask.project_id), |lesson| {
        held(ask, &supplies, lesson)
    });
    for lesson in project_pool(ask.snapshot, ask.project_id) {
        if !seen.insert(lesson.id) {
            continue;
        }
        if is_worked_example(lesson.topic.as_deref()) {
            examples.push(lesson);
            continue;
        }
        tally.pool = tally.pool.saturating_add(1);
        let has_it =
            || ask.snapshot.repeats_one_of(lesson.id, &present) || said.states(&lesson.text);
        let dropped = dropped(ask, &supplies, lesson).or_else(|| has_it().then_some(Dropped::Held));
        match dropped {
            Some(filter) => tally.drop_one(filter),
            None => kept.push(lesson),
        }
    }
    let example = best_example(ask, &supplies, &examples, &mut tally);
    Offers {
        lessons: kept,
        example,
        tally,
    }
}

impl<'a> Offers<'a> {
    pub fn choose(&mut self, snapshot: &LessonSnapshot, ask: Ask<'_>) -> Selection<'a> {
        let (session, limit) = (ask.session, ask.limit);
        let beside = self.example.map(|example| {
            let placed = placed_beside(&self.lessons, example, snapshot, ask.clone());
            (example, placed)
        });
        let mut selection =
            snapshot
                .relevance
                .select_distinct(&self.lessons, ask, &snapshot.repeats);
        if let Some((example, placed)) = beside {
            match placed {
                None => selection.below_floor += 1,
                Some(_) if goes_out_anyway(&selection.chosen, example) => {
                    self.tally.drop_one(Dropped::Held);
                }
                Some(placed) if has_room(&selection.chosen, example, limit) => {
                    offer_last(session, &mut selection, placed);
                }
                Some(_) => selection.over_budget += 1,
            }
        }
        self.tally.ranked(&selection);
        selection
    }
}

fn placed_beside<'a>(
    lessons: &[&'a InjectableLesson],
    example: &'a InjectableLesson,
    snapshot: &LessonSnapshot,
    ask: Ask<'_>,
) -> Option<Placed<'a>> {
    let mut beside = lessons.to_vec();
    beside.push(example);
    snapshot
        .relevance
        .select_distinct(&beside, ask, &snapshot.repeats)
        .considered
        .into_iter()
        .find(|one| one.placed.lesson.id == example.id && one.left_at == LeftAt::Chosen)
        .map(|one| one.placed)
}

fn offer_last<'a>(session: &str, selection: &mut Selection<'a>, placed: Placed<'a>) {
    let asked_like_any_other = Choice {
        selection: None,
        ..placed.choice
    };
    let placed = Placed {
        choice: asked_like_any_other,
        ..placed
    };
    remember_choice(
        session,
        placed.lesson.id,
        (placed.relevance, asked_like_any_other),
    );
    selection.chosen.push(placed.lesson);
    selection.considered.push(Considered {
        placed,
        left_at: LeftAt::Chosen,
    });
}

fn goes_out_anyway(chosen: &[&InjectableLesson], example: &InjectableLesson) -> bool {
    WorkedExample::read(&example.text).is_some_and(|example| {
        chosen
            .iter()
            .any(|lesson| example.method_is_stated_in(&lesson.text))
    })
}

fn has_room(chosen: &[&InjectableLesson], example: &InjectableLesson, limit: usize) -> bool {
    let bytes: usize = chosen.iter().map(|lesson| lesson.text.len()).sum();
    chosen.len() < limit && bytes + example.text.len() <= MOST_BYTES
}

struct Matching<'a> {
    met: f32,
    turn: String,
    lesson: &'a InjectableLesson,
    example: WorkedExample,
}

fn best_first<'a>(ask: &CandidateAsk<'_>, examples: &[&'a InjectableLesson]) -> Vec<Matching<'a>> {
    let now = ask.now.situation();
    let mut matching: Vec<Matching<'a>> = examples
        .iter()
        .filter_map(|lesson| {
            let example = WorkedExample::read(&lesson.text)?;
            Some(Matching {
                met: example.cue_met(&now)?,
                turn: turn(ask, lesson.id),
                lesson,
                example,
            })
        })
        .collect();
    matching.sort_by(|a, b| b.met.total_cmp(&a.met).then_with(|| a.turn.cmp(&b.turn)));
    matching
}

fn turn(ask: &CandidateAsk<'_>, lesson_id: i64) -> String {
    let (session, now) = (ask.session_id, ask.now);
    let of_this_prompt = format!("{session}\n{}\n{}\n{lesson_id}", now.prompt, now.last_reply);
    hex::encode(Sha256::digest(of_this_prompt))
}

fn best_example<'a>(
    ask: &CandidateAsk<'a>,
    supplies: &Supplies<'_>,
    examples: &[&'a InjectableLesson],
    tally: &mut SupplyTally,
) -> Option<&'a InjectableLesson> {
    if examples.is_empty() {
        return None;
    }
    let known = ask.now.all_words();
    for Matching {
        lesson, example, ..
    } in best_first(ask, examples)
    {
        tally.pool = tally.pool.saturating_add(1);
        let reason = example_dropped(ask, supplies, lesson)
            .or_else(|| has_the_method(ask, supplies, &example, &known).then_some(Dropped::Held));
        match reason {
            Some(filter) => tally.drop_one(filter),
            None => return Some(lesson),
        }
    }
    None
}

fn example_dropped(
    ask: &CandidateAsk<'_>,
    supplies: &Supplies<'_>,
    lesson: &InjectableLesson,
) -> Option<Dropped> {
    dropped(ask, supplies, lesson).or_else(|| {
        if ask.snapshot.withholds_content(lesson) {
            Some(Dropped::TopicWithheld)
        } else if ask.snapshot.relevance.standing(supplies, lesson) != Standing::Fresh {
            Some(Dropped::Held)
        } else {
            None
        }
    })
}

fn has_the_method(
    ask: &CandidateAsk<'_>,
    supplies: &Supplies<'_>,
    example: &WorkedExample,
    known: &HashSet<String>,
) -> bool {
    let reads_rules = reads_rules_file(ask.session_id);
    example.method_is(Known::Mentioned, known)
        || project_pool(ask.snapshot, ask.project_id)
            .filter(|lesson| !is_worked_example(lesson.topic.as_deref()))
            .filter(|lesson| {
                ask.snapshot.withholds_content(lesson)
                    || (reads_rules && !lesson.route.is_injection())
                    || held(ask, supplies, lesson)
            })
            .any(|lesson| example.method_is_stated_in(&lesson.text))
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

fn placed(ask: &CandidateAsk<'_>, lesson: &InjectableLesson) -> bool {
    ask.placed_versions
        .and_then(|versions| versions.get(&lesson.id))
        .is_some_and(|placed| *placed == revision(lesson))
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
    } else if held(ask, supplies, lesson) || placed(ask, lesson) {
        Some(Dropped::Held)
    } else if ask.leave_out.covers(ask.snapshot, lesson) {
        Some(Dropped::TopicWithheld)
    } else if ask.jev_earlier && held_earlier(ask, lesson) {
        Some(Dropped::JevHeldEarlier)
    } else {
        None
    }
}

fn held_earlier(ask: &CandidateAsk<'_>, lesson: &InjectableLesson) -> bool {
    let Some(hold) = decided::hold(ask.session_id, lesson.id) else {
        return false;
    };
    let now = ask
        .snapshot
        .relevance
        .prompt_match(ask.session_id, ask.query, lesson.id);
    !hold.is_overtaken_by(now)
}
