use crate::lesson_cache::relevance::Selection;
use crate::reminders::supply_floor::rows::ForPrompt;
use crate::state::AppState;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub use crate::store::persistence::lesson_injections::supply_calls::{SupplyCall, SupplyTally};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    NotInjection,
    Agent,
    Own,
    Held,
    TopicWithheld,
    JevHeldEarlier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupplyReason {
    Supplied,
    Off,
    StateUnknown,
    NoCandidates,
    Own,
    Held,
    TopicWithheld,
    JevHeldEarlier,
    BelowFloor,
    SituationHeld,
    Unlikely,
    OverBudget,
    JevHeld,
    NotYet,
    NoAnswer,
}

impl SupplyReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Supplied => "supplied",
            Self::Off => "off",
            Self::StateUnknown => "state_unknown",
            Self::NoCandidates => "no_candidates",
            Self::Own => "own",
            Self::Held => "held",
            Self::TopicWithheld => "topic_withheld",
            Self::JevHeldEarlier => "jev_held_earlier",
            Self::BelowFloor => "below_floor",
            Self::SituationHeld => "situation_held",
            Self::Unlikely => "unlikely",
            Self::OverBudget => "over_budget",
            Self::JevHeld => "jev_held",
            Self::NotYet => "not_yet",
            Self::NoAnswer => "no_answer",
        }
    }
}

fn count(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

impl SupplyTally {
    pub fn drop_one(&mut self, dropped: Dropped) {
        let counter = match dropped {
            Dropped::NotInjection => &mut self.not_injection,
            Dropped::Agent => &mut self.agent,
            Dropped::Own => &mut self.own,
            Dropped::Held => &mut self.held,
            Dropped::TopicWithheld => &mut self.topic_withheld,
            Dropped::JevHeldEarlier => &mut self.jev_held_earlier,
        };
        *counter = counter.saturating_add(1);
    }

    pub fn ranked(&mut self, selection: &Selection<'_>) {
        self.below_floor = count(selection.below_floor);
        self.situation_held = count(selection.situation_held);
        self.unlikely = count(selection.unlikely);
        self.over_budget = count(selection.over_budget);
        self.best_score = selection.best_score;
        self.best_probability = selection.best_probability;
        self.floor = selection.floor;
        self.semantic_ready = Some(selection.semantic_ready);
    }

    pub fn jev_kept<T>(&mut self, asked: usize, kept: &ForPrompt<T>) {
        let left_out = asked.saturating_sub(kept.rows.len());
        self.not_yet = count(kept.not_yet);
        self.no_answer = count(kept.no_answer);
        self.jev_held = count(left_out.saturating_sub(kept.not_yet + kept.no_answer));
        self.supplied = count(kept.rows.len());
    }

    pub fn held_since(&mut self, lessons: usize) {
        self.held = self.held.saturating_add(count(lessons));
        self.supplied = self.supplied.saturating_sub(count(lessons));
    }

    pub fn reason(&self) -> SupplyReason {
        if self.supplied > 0 {
            return SupplyReason::Supplied;
        }
        let steps = [
            (self.not_injection + self.agent, SupplyReason::NoCandidates),
            (self.own, SupplyReason::Own),
            (self.held, SupplyReason::Held),
            (self.topic_withheld, SupplyReason::TopicWithheld),
            (self.jev_held_earlier, SupplyReason::JevHeldEarlier),
            (self.below_floor, SupplyReason::BelowFloor),
            (self.situation_held, SupplyReason::SituationHeld),
            (self.unlikely, SupplyReason::Unlikely),
            (self.over_budget, SupplyReason::OverBudget),
            (self.jev_held, SupplyReason::JevHeld),
            (self.not_yet, SupplyReason::NotYet),
            (self.no_answer, SupplyReason::NoAnswer),
        ];
        let mut remaining = self.pool;
        let mut last_drop = SupplyReason::NoCandidates;
        for (dropped, reason) in steps {
            remaining -= dropped;
            if remaining <= 0 {
                return reason;
            }
            if dropped > 0 {
                last_drop = reason;
            }
        }
        last_drop
    }
}

pub fn spawn_record_supply(state: &AppState, session: &str, route: &'static str, call: Outcome) {
    let Some(persist) = state.persist.clone() else {
        return;
    };
    let call = SupplyCall {
        session_uuid: session.to_owned(),
        route,
        reason: call.reason().code(),
        tally: call.tally,
    };
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        match persist.lessons().record_lesson_supply_call(&call).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::debug!(session_id = %call.session_uuid, "lesson supply call not recorded: the session has no row yet");
            }
            Err(error) => {
                tracing::warn!(session_id = %call.session_uuid, %error, "lesson supply call write failed");
            }
        }
    });
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub tally: SupplyTally,
    pub early: Option<SupplyReason>,
}

impl Outcome {
    pub fn early(reason: SupplyReason) -> Self {
        Self {
            tally: SupplyTally::default(),
            early: Some(reason),
        }
    }

    pub fn reason(&self) -> SupplyReason {
        self.early.unwrap_or_else(|| self.tally.reason())
    }
}
