use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use super::detours::{Detour, detours};
use super::evidence::{SavedLesson, SessionEvidence, Turn};
use super::recoveries::{Recovery, recoveries};
use super::steps::Step;
use super::{Discovery, EarlierLesson, Signal};
use crate::learning_audit::fetch::Window;

const HARD_FAILED_RUNS: usize = 3;
const HARD_STEPS: usize = 15;
const MOST_REQUESTS: usize = 24;
const SHORTEST_NAME: usize = 5;
const COMMON_NAMES: [&str; 6] = ["cargo", "tests", "scripts", "python", "python3", "--all"];

#[derive(Debug, Default)]
pub(super) struct Found {
    pub(super) discoveries: Vec<Discovery>,
    pub(super) quick_fixes: usize,
    pub(super) already_saved: usize,
}

struct Reader<'a> {
    session: &'a SessionEvidence,
    window: &'a Window,
    found: BTreeMap<(i64, String), Discovery>,
    quick_fixes: usize,
    already_saved: usize,
}

fn in_window(window: &Window, at: Option<DateTime<Utc>>) -> bool {
    at.is_some_and(|at| window.start <= at && at < window.end)
}

fn names(lines: &[String]) -> BTreeSet<&str> {
    lines
        .iter()
        .flat_map(|line| line.split_whitespace())
        .filter(|word| !word.starts_with('-'))
        .map(|word| word.rsplit('/').next().unwrap_or(word))
        .filter(|name| name.len() >= SHORTEST_NAME && !COMMON_NAMES.contains(name))
        .filter(|name| name.contains(|ch: char| ch.is_ascii_alphabetic()))
        .collect()
}

pub(super) fn lessons_overtaken_by<'a>(
    lessons: &'a [SavedLesson],
    recovery: &Recovery,
    steps: &[&Step],
) -> Vec<&'a SavedLesson> {
    let open = steps[recovery.first()].request_id..steps[recovery.success].request_id;
    let names = names(&recovery.lines);
    lessons
        .iter()
        .filter(|lesson| {
            lesson
                .saved_request_id
                .is_some_and(|saved| open.contains(&saved))
        })
        .filter(|lesson| names.iter().any(|name| lesson.text.contains(name)))
        .collect()
}

fn requests(steps: &[&Step], indexes: impl IntoIterator<Item = usize>) -> BTreeSet<i64> {
    indexes.into_iter().map(|at| steps[at].request_id).collect()
}

pub(super) fn recovery_requests(recovery: &Recovery, steps: &[&Step]) -> Vec<i64> {
    let anchors = [
        recovery.failures.first(),
        recovery.failures.last(),
        recovery.readings.first(),
        recovery.changes.last(),
        Some(&recovery.success),
    ];
    let mut kept = requests(steps, anchors.into_iter().flatten().copied());
    let rest = recovery
        .failures
        .iter()
        .chain(&recovery.readings)
        .chain(&recovery.changes)
        .copied();
    for request in requests(steps, rest).into_iter().rev() {
        if kept.len() >= MOST_REQUESTS {
            break;
        }
        kept.insert(request);
    }
    kept.into_iter().collect()
}

fn actor(agent: Option<i64>) -> &'static str {
    if agent.is_some() { "subagent" } else { "main" }
}

fn stable_kind(name: &str, agent: Option<i64>) -> String {
    agent.map_or_else(|| name.to_owned(), |agent| format!("{name}/agent-{agent}"))
}

fn discovery(
    signal: Signal,
    name: &str,
    turn: &Turn,
    agent: Option<i64>,
    request_ids: Vec<i64>,
) -> Option<Discovery> {
    Some(Discovery {
        project_id: turn.project_id,
        session_id: turn.session_id,
        turn_id: turn.id,
        request_id: *request_ids.last()?,
        kind: stable_kind(name, agent),
        request_ids,
        signal,
        project: turn.project_path.clone(),
        session_uuid: turn.session_uuid.clone(),
        actor: actor(agent),
        agent_instance_id: agent,
        check: None,
        failed_runs: 0,
        hidden_failures: 0,
        changes: 0,
        steps: 0,
        turns: 1,
        passed: None,
        reaction: turn.reaction.clone(),
        more_in_turn: 0,
        earlier_lessons: Vec::new(),
    })
}

impl<'a> Reader<'a> {
    fn turn_of(&self, step: &Step) -> Option<&'a Turn> {
        let turns = &self.session.turns;
        // A turn indexed after the cutoff must never redirect evidence to its predecessor.
        if let Some(id) = step.turn_id {
            return turns.iter().find(|turn| turn.id == id);
        }
        // Older worker requests can lack a turn ID and outlive the last main request.
        step.agent_instance_id?;
        turns
            .iter()
            .rev()
            .find(|turn| turn.start_request_id <= step.request_id)
            .filter(|turn| turn.closed_at.is_none_or(|end| step.requested_at <= end))
    }

    fn saved_afterwards(&self, turn: &Turn, request_id: i64) -> bool {
        let rest_of_turn = request_id..=turn.end_request_id.max(request_id);
        self.session.lessons.iter().any(|lesson| {
            lesson
                .saved_request_id
                .is_some_and(|saved| rest_of_turn.contains(&saved))
        })
    }

    fn keep(&mut self, turn: &Turn, discovery: Discovery) {
        if self.saved_afterwards(turn, discovery.request_id) {
            self.already_saved += 1;
            return;
        }
        let key = (discovery.turn_id, discovery.kind.clone());
        let Some(known) = self.found.remove(&key) else {
            self.found.insert(key, discovery);
            return;
        };
        let more_in_turn = known.more_in_turn + 1;
        let kept = if discovery.steps > known.steps {
            discovery
        } else {
            known
        };
        self.found.insert(
            key,
            Discovery {
                more_in_turn,
                ..kept
            },
        );
    }

    fn recovery(&mut self, recovery: &Recovery, steps: &[&Step]) {
        let success = steps[recovery.success];
        if !in_window(self.window, success.answered_at) {
            return;
        }
        let Some(turn) = self.turn_of(success) else {
            return;
        };
        let turns: BTreeSet<Option<i64>> = recovery
            .failures
            .iter()
            .chain([&recovery.success])
            .map(|at| self.turn_of(steps[*at]).map(|turn| turn.id))
            .collect();
        let earlier: Vec<EarlierLesson> =
            lessons_overtaken_by(&self.session.lessons, recovery, steps)
                .into_iter()
                .map(|lesson| EarlierLesson {
                    lesson_id: lesson.id,
                    later_supplies: 0,
                    later_sessions: 0,
                })
                .collect();
        let took_work = recovery.failures.len() >= HARD_FAILED_RUNS
            || recovery.length() >= HARD_STEPS
            || turns.len() > 1;
        if !took_work && earlier.is_empty() {
            self.quick_fixes += 1;
            return;
        }
        let name = format!("recovered_{}", recovery.family.code());
        let found = discovery(
            Signal::RecoveredCheck,
            &name,
            turn,
            success.agent_instance_id,
            recovery_requests(recovery, steps),
        );
        if let Some(found) = found {
            self.keep(
                turn,
                Discovery {
                    check: Some(recovery.family.code()),
                    failed_runs: recovery.failures.len(),
                    hidden_failures: recovery.hidden_failures,
                    changes: recovery.changes.len(),
                    steps: recovery.length(),
                    turns: turns.len(),
                    passed: recovery.passed,
                    earlier_lessons: earlier,
                    ..found
                },
            );
        }
    }

    fn detour(&mut self, detour: &Detour, steps: &[&Step]) {
        let success = steps[detour.success];
        let Some(turn) = self
            .turn_of(success)
            .filter(|turn| in_window(self.window, turn.known_success_at(success.answered_at)))
        else {
            return;
        };
        let evidence = std::iter::once(detour.attempt)
            .chain(detour.between.iter().copied())
            .chain([detour.success]);
        let found = discovery(
            Signal::OtherRoute,
            "other_route",
            turn,
            success.agent_instance_id,
            requests(steps, evidence).into_iter().collect(),
        );
        if let Some(found) = found {
            let steps = detour.success - detour.attempt;
            self.keep(turn, Discovery { steps, ..found });
        }
    }

    fn observation_held(&self, turn: &Turn) -> bool {
        self.session
            .steps
            .iter()
            .find(|step| Some(step.id) == turn.observation_use_id)
            .is_none_or(|step| {
                !step.reported_failure()
                    && !step.stalled()
                    && !super::checks::tallies(step.output())
                        .iter()
                        .any(|(_, tally)| tally.failed > 0)
            })
    }

    fn clean_success(&mut self, turn: &Turn) {
        let (Some(change), Some(seen)) = (turn.change_request_id, turn.observation_request_id)
        else {
            return;
        };
        let already_told = self.found.keys().any(|(turn_id, _)| *turn_id == turn.id);
        if already_told
            || !in_window(self.window, turn.known_success_at(turn.observation_at))
            || !self.observation_held(turn)
        {
            return;
        }
        let evidence: BTreeSet<i64> = (turn.changer == turn.observer)
            .then_some(change)
            .into_iter()
            .chain([seen])
            .collect();
        let found = discovery(
            Signal::CleanSuccess,
            "clean_success",
            turn,
            turn.observer,
            evidence.into_iter().collect(),
        );
        if let Some(found) = found {
            self.keep(turn, found);
        }
    }
}

pub(super) fn by_actor(steps: &[Step]) -> BTreeMap<Option<i64>, Vec<&Step>> {
    let mut actors: BTreeMap<Option<i64>, Vec<&Step>> = BTreeMap::new();
    for step in steps {
        actors.entry(step.agent_instance_id).or_default().push(step);
    }
    actors
}

pub(super) fn session_discoveries(session: &SessionEvidence, window: &Window) -> Found {
    let mut reader = Reader {
        session,
        window,
        found: BTreeMap::new(),
        quick_fixes: 0,
        already_saved: 0,
    };
    for steps in by_actor(&session.steps).values() {
        for recovery in recoveries(steps) {
            reader.recovery(&recovery, steps);
        }
        for detour in detours(steps) {
            reader.detour(&detour, steps);
        }
    }
    for turn in &session.turns {
        reader.clean_success(turn);
    }
    Found {
        discoveries: reader.found.into_values().collect(),
        quick_fixes: reader.quick_fixes,
        already_saved: reader.already_saved,
    }
}
