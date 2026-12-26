use serde::Serialize;

use super::confirm::Verdict;

const BUSY_FROM_PROMPTS: i64 = 20;
const NEWEST_PROMPTS: i64 = 100;
const IN_TIME: i64 = 95;
const SESSIONS: i64 = 30;
const COSTS_TO_JUDGE: i64 = 20;
const MOST_MICROS: i64 = 5_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct MachineTimes {
    pub machine: String,
    pub prompts: i64,
    pub tried: i64,
    pub cost_p95_us: Option<i64>,
    pub newest: i64,
    pub sessions: i64,
    pub in_time: i64,
    pub late: i64,
    pub not_told: i64,
    pub without_trace: i64,
    pub cut_off: i64,
    pub told_p95_ms: Option<i32>,
    pub projected_no_question: i64,
    pub projected_no_question_when_late: i64,
}

pub fn too_slow(machines: &[MachineTimes]) -> Option<String> {
    machines.iter().find_map(MachineTimes::too_slow)
}

pub fn in_time(machines: &[MachineTimes]) -> Verdict {
    if let Some(slow) = too_slow(machines) {
        return Verdict::Fails(slow);
    }
    let busy: Vec<&MachineTimes> = machines.iter().filter(|one| one.is_busy()).collect();
    if busy.is_empty() {
        return Verdict::Waits(format!(
            "no machine has served {BUSY_FROM_PROMPTS} real prompts since it is tried"
        ));
    }
    let mut open: Vec<String> = busy.iter().filter_map(|one| one.still_open()).collect();
    let sessions: i64 = busy.iter().map(|one| one.sessions).sum();
    if sessions < SESSIONS {
        open.push(format!(
            "its timed prompts are from {sessions} of {SESSIONS} sessions"
        ));
    }
    if open.is_empty() {
        Verdict::Holds
    } else {
        Verdict::Waits(open.join("; "))
    }
}

impl MachineTimes {
    fn is_busy(&self) -> bool {
        self.prompts >= BUSY_FROM_PROMPTS
    }

    fn still_open(&self) -> Option<String> {
        let machine = &self.machine;
        if self.newest < NEWEST_PROMPTS || self.cost_p95_us.is_none() {
            return Some(format!(
                "machine {machine} timed it in {} of {NEWEST_PROMPTS} real prompts",
                self.newest
            ));
        }
        (self.in_time < IN_TIME).then(|| {
            format!(
                "machine {machine} answered {} of its newest {NEWEST_PROMPTS} prompts in time and {IN_TIME} are wanted ({} were late, {} told nothing)",
                self.in_time, self.late, self.not_told
            )
        })
    }

    fn too_slow(&self) -> Option<String> {
        let cost = self.cost_p95_us.filter(|cost| *cost > MOST_MICROS)?;
        (self.tried >= COSTS_TO_JUDGE).then(|| {
            format!(
                "it takes {cost} microseconds of a prompt on machine {} (all but the slowest 5% take less), {MOST_MICROS} at most",
                self.machine
            )
        })
    }
}

#[cfg(test)]
#[path = "in_time_tests.rs"]
mod tests;
