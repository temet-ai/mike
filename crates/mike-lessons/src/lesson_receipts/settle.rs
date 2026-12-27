use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::action::{Action, Called};
use super::moment::Moment;
use super::obligation::{Checkable, Obligation, Polarity};

pub const LESSON_ACTION: &str = "lesson_action_v3";
pub const LESSON_MOMENT: &str = "lesson_moment_v3";
pub const CARD_THREAD: &str = "card_thread_v1";
pub const TOPIC_RECALL: &str = "topic_recall_v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Used,
    Ignored,
    NotApplicable,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Used => "used",
            Self::Ignored => "ignored",
            Self::NotApplicable => "not_applicable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsettled {
    NotExposed,
    NoCapture,
    NoCheckableAction,
    AlreadyDoing,
    ToldByPrompt,
    Conflict,
    OpportunityUnclear,
    AdherenceUnknown,
    AccessedOnly,
}

impl Unsettled {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotExposed => "not_exposed",
            Self::NoCapture => "no_capture",
            Self::NoCheckableAction => "no_checkable_action",
            Self::AlreadyDoing => "already_doing",
            Self::ToldByPrompt => "told_by_prompt",
            Self::Conflict => "conflict",
            Self::OpportunityUnclear => "opportunity_unclear",
            Self::AdherenceUnknown => "adherence_unknown",
            Self::AccessedOnly => "accessed_only",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub use_id: i64,
    pub request_id: i64,
    pub at: DateTime<Utc>,
    pub tool: String,
    pub command: Option<String>,
    pub slug: Option<String>,
    pub failed: Option<bool>,
    pub before: bool,
}

impl Call {
    pub(super) fn called(&self) -> Called<'_> {
        Called {
            tool: &self.tool,
            command: self.command.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Window {
    pub turn_id: i64,
    pub exposed_at: Option<DateTime<Utc>>,
    pub unfinished_requests: i64,
    pub calls: Vec<Call>,
    pub named_by_prompt: Vec<String>,
    pub moment_seen: Option<bool>,
    pub names_seen: Option<bool>,
    pub proven: Vec<GitMove>,
    pub earlier_in_turn: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitMove {
    pub use_id: i64,
    pub did: Vec<String>,
    pub event_id: i64,
}

impl Window {
    fn proof(&self, moment: &Moment, call: &Call) -> Option<&GitMove> {
        self.proven.iter().find(|made| {
            made.use_id == call.use_id && made.did.iter().any(|did| moment.came_with_a(did))
        })
    }

    fn is_the_moment(&self, moment: &Moment, call: &Call) -> bool {
        moment.came_with(&call.called()) || self.proof(moment, call).is_some()
    }

    fn moment_call(&self, moment: &Moment) -> Option<&Call> {
        let mut later = self.calls.iter().filter(|call| !call.before);
        let by_command = later.clone().find(|call| moment.came_with(&call.called()));
        by_command.or_else(|| later.find(|call| self.proof(moment, call).is_some()))
    }

    fn ran(&self, action: &Action) -> bool {
        self.calls.iter().any(|call| action.done_by(&call.called()))
    }

    fn unaided_success(&self, action: &Action) -> Option<&Call> {
        self.calls
            .iter()
            .filter(|call| call.before && call.failed == Some(false))
            .filter(|call| self.earlier_in_turn.contains(&call.use_id))
            .filter(|call| action.done_by(&call.called()))
            .max_by_key(|call| call.use_id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub result: Result<Verdict, Unsettled>,
    pub source: &'static str,
    pub source_key: String,
    pub applicable: Option<bool>,
    pub both_ways: Option<bool>,
    pub followed: Option<bool>,
    pub before_supply: Option<bool>,
    pub accessed: Option<bool>,
    pub action_failed: Option<bool>,
    pub evidence: Value,
}

impl Receipt {
    fn unsettled(why: Unsettled, source: &'static str, window: &Window) -> Self {
        Self {
            result: Err(why),
            source,
            source_key: format!("turn:{}", window.turn_id),
            applicable: None,
            both_ways: None,
            followed: None,
            before_supply: None,
            accessed: None,
            action_failed: None,
            evidence: json!({}),
        }
    }

    fn of_call(
        result: Result<Verdict, Unsettled>,
        source: &'static str,
        call: &Call,
        action: &str,
    ) -> Self {
        Self {
            result,
            source,
            source_key: format!("tool:{}", call.use_id),
            applicable: Some(true),
            both_ways: None,
            followed: None,
            before_supply: None,
            accessed: None,
            action_failed: call.failed,
            evidence: json!({"action": action, "tool_use_id": call.use_id, "at": call.at}),
        }
    }
}

impl Receipt {
    pub fn beside_the_operator(self, said: Option<&str>) -> Self {
        let Some(said) = said else {
            return self;
        };
        let agrees = match self.result {
            Ok(Verdict::Used) => matches!(said, "used" | "came_back"),
            Ok(Verdict::Ignored) => matches!(said, "ignored" | "corrected_anyway"),
            Ok(Verdict::NotApplicable) => said == "not_applicable",
            Err(_) => self.applicable != Some(true) || said != "not_applicable",
        };
        if agrees {
            return self;
        }
        Self {
            result: Err(Unsettled::Conflict),
            applicable: None,
            followed: None,
            evidence: json!({"operator": said, "against": self.evidence}),
            ..self
        }
    }
}

struct Done<'a> {
    action: &'a Action,
    call: &'a Call,
    before: bool,
    told: bool,
}

fn first_done<'a>(action: &'a Action, window: &'a Window) -> Option<Done<'a>> {
    let call = window
        .calls
        .iter()
        .find(|call| !call.before && action.done_by(&call.called()))?;
    Some(Done {
        action,
        call,
        before: window
            .calls
            .iter()
            .any(|call| call.before && action.done_by(&call.called())),
        told: window.named_by_prompt.contains(&action.phrase()),
    })
}

fn followed(done: &[Done<'_>]) -> Option<Receipt> {
    let credited = done.iter().find(|done| !done.before && !done.told);
    let shown = credited.or(done.first())?;
    let result = if credited.is_some() {
        Ok(Verdict::Used)
    } else if shown.before {
        Err(Unsettled::AlreadyDoing)
    } else {
        Err(Unsettled::ToldByPrompt)
    };
    let mut receipt = Receipt::of_call(result, LESSON_ACTION, shown.call, &shown.action.label());
    receipt.followed = Some(true);
    receipt.before_supply = Some(shown.before);
    Some(receipt)
}

fn by_actions(checkable: &Checkable, window: &Window) -> Option<Receipt> {
    let done = |wanted: Polarity| -> Vec<Done<'_>> {
        checkable
            .obligations
            .iter()
            .filter(|found| {
                found.polarity == wanted && !(wanted == Polarity::Forbid && found.conditional)
            })
            .filter_map(|found| first_done(&found.action, window))
            .collect()
    };
    let (required, forbidden) = (done(Polarity::Require), done(Polarity::Forbid));
    let Some(broken) = forbidden.first() else {
        return followed(&required);
    };
    let result = if !required.is_empty() {
        Err(Unsettled::Conflict)
    } else if broken.told {
        Err(Unsettled::ToldByPrompt)
    } else {
        Ok(Verdict::Ignored)
    };
    let mut receipt = Receipt::of_call(result, LESSON_ACTION, broken.call, &broken.action.label());
    receipt.followed = required.is_empty().then_some(false);
    receipt.before_supply = Some(broken.before);
    Some(receipt)
}

fn only_before(checkable: &Checkable, window: &Window) -> Option<Receipt> {
    let (required, forbidden): (Vec<&Obligation>, Vec<&Obligation>) = checkable
        .obligations
        .iter()
        .partition(|found| found.polarity == Polarity::Require);
    if forbidden.iter().any(|found| window.ran(&found.action)) {
        return None;
    }
    let done = required
        .iter()
        .map(|found| window.unaided_success(&found.action))
        .collect::<Option<Vec<&Call>>>()?;
    let (named, call) = (required.first()?, done.first()?);
    let told = |found: &&Obligation| window.named_by_prompt.contains(&found.action.phrase());
    let why = if required.iter().any(told) {
        Unsettled::ToldByPrompt
    } else {
        Unsettled::AlreadyDoing
    };
    let mut receipt = Receipt::of_call(Err(why), LESSON_ACTION, call, &named.action.label());
    receipt.applicable = None;
    receipt.before_supply = Some(true);
    Some(receipt)
}

fn by_moment(moment: &Moment, window: &Window) -> Option<Receipt> {
    if let Some(call) = window.moment_call(moment) {
        let mut receipt = Receipt::of_call(
            Err(Unsettled::AdherenceUnknown),
            LESSON_MOMENT,
            call,
            moment.kind(),
        );
        receipt.action_failed = None;
        return Some(receipt);
    }
    if window.moment_seen? {
        return None;
    }
    let mut receipt = Receipt::unsettled(Unsettled::NoCapture, LESSON_MOMENT, window);
    if window.unfinished_requests == 0 {
        receipt.result = Ok(Verdict::NotApplicable);
        receipt.applicable = Some(false);
        receipt.evidence = json!({"moment": moment.kind(), "looked_for": moment.seen_by()});
    }
    Some(receipt)
}

pub fn lesson(checkable: &Checkable, window: &Window) -> Receipt {
    let mut receipt = settled_lesson(checkable, window);
    receipt.both_ways = Some(checkable.shows_both());
    if window.exposed_at.is_some() {
        note_the_subject(&mut receipt, checkable, window);
    }
    receipt
}

fn note_the_subject(receipt: &mut Receipt, checkable: &Checkable, window: &Window) {
    let Some(moment) = checkable.exact_moment() else {
        return;
    };
    let came = moment_came(moment, window);
    let used = receipt.result == Ok(Verdict::Used);
    let acted = if !checkable.can_be_missed {
        None
    } else if used {
        Some(true)
    } else {
        was_missed(moment, checkable, window).then_some(false)
    };
    let known = [
        ("moment_came", came),
        ("names_seen", window.names_seen),
        ("acted", acted),
    ];
    for (name, answer) in known {
        if let Some(answer) = answer {
            receipt.evidence[name] = answer.into();
        }
    }
    let by_event = window
        .moment_call(moment)
        .filter(|call| !moment.came_with(&call.called()))
        .and_then(|call| window.proof(moment, call));
    if let Some(made) = by_event {
        receipt.evidence["change_event"] = made.event_id.into();
    }
    if acted == Some(false) {
        receipt.evidence["names"] = json!(checkable.names);
    }
}

fn moment_came(moment: &Moment, window: &Window) -> Option<bool> {
    let came = window.moment_call(moment).is_some();
    let is_whole = window.unfinished_requests == 0;
    came.then_some(true)
        .or_else(|| (window.moment_seen == Some(false) && is_whole).then_some(false))
}

fn was_missed(moment: &Moment, checkable: &Checkable, window: &Window) -> bool {
    let passed = window.calls.iter().any(|call| {
        !call.before && call.failed != Some(true) && window.is_the_moment(moment, call)
    });
    let mut ordered = checkable.obligations.iter();
    let was_done = ordered.any(|one| window.ran(&one.action));
    passed && !was_done && window.names_seen == Some(false) && window.unfinished_requests == 0
}

fn settled_lesson(checkable: &Checkable, window: &Window) -> Receipt {
    if window.exposed_at.is_none() {
        return Receipt::unsettled(Unsettled::NotExposed, LESSON_ACTION, window);
    }
    if let Some(receipt) = by_actions(checkable, window) {
        return receipt;
    }
    let at_moment = checkable
        .moment
        .as_ref()
        .and_then(|moment| by_moment(moment, window));
    match (at_moment, only_before(checkable, window)) {
        (None, Some(earlier)) => return earlier,
        (Some(came), Some(earlier)) if came.result == Err(Unsettled::AdherenceUnknown) => {
            return Receipt {
                applicable: came.applicable,
                source_key: came.source_key,
                ..earlier
            };
        }
        (Some(receipt), _) => return receipt,
        (None, None) => {}
    }
    let nothing_to_check = checkable.obligations.is_empty() && checkable.moment.is_none();
    let why = if nothing_to_check {
        Unsettled::NoCheckableAction
    } else {
        Unsettled::OpportunityUnclear
    };
    Receipt::unsettled(why, LESSON_ACTION, window)
}

pub const CARD_WRITES: [&str; 2] = ["work_thread_checkpoint", "work_thread_add_entry"];
pub const CARD_READ: &str = "work_thread_get";

pub fn card(slug: &str, window: &Window) -> Receipt {
    if window.exposed_at.is_none() {
        return Receipt::unsettled(Unsettled::NotExposed, CARD_THREAD, window);
    }
    let on_thread = |call: &&Call| call.slug.as_deref() == Some(slug);
    let writes = |call: &&Call| CARD_WRITES.contains(&super::action::bare_tool(&call.tool));
    let after: Vec<&Call> = window
        .calls
        .iter()
        .filter(|call| !call.before)
        .filter(on_thread)
        .collect();
    let before = window
        .calls
        .iter()
        .filter(|call| call.before)
        .any(|call| on_thread(&call));
    let told = window.named_by_prompt.iter().any(|phrase| phrase == slug);
    let read = after
        .iter()
        .any(|call| super::action::bare_tool(&call.tool) == CARD_READ);
    let Some(call) = after
        .iter()
        .copied()
        .find(|call| writes(call))
        .or(after.first().copied())
    else {
        let mut receipt = Receipt::unsettled(Unsettled::OpportunityUnclear, CARD_THREAD, window);
        receipt.accessed = (window.unfinished_requests == 0).then_some(false);
        return receipt;
    };
    let wrote = writes(&call);
    let result = match (wrote, before, told) {
        (false, _, _) => Err(Unsettled::AccessedOnly),
        (true, true, _) => Err(Unsettled::AlreadyDoing),
        (true, false, true) => Err(Unsettled::ToldByPrompt),
        (true, false, false) => Ok(Verdict::Used),
    };
    let mut receipt = Receipt::of_call(
        result,
        CARD_THREAD,
        call,
        super::action::bare_tool(&call.tool),
    );
    receipt.applicable = wrote.then_some(true);
    receipt.followed = wrote.then_some(true);
    receipt.before_supply = Some(before);
    receipt.accessed = Some(read);
    receipt
}

pub fn topic(came: bool, window: &Window) -> Receipt {
    let why = match (window.exposed_at.is_some(), came) {
        (false, _) => Unsettled::NotExposed,
        (true, true) => Unsettled::AccessedOnly,
        (true, false) => Unsettled::OpportunityUnclear,
    };
    let mut receipt = Receipt::unsettled(why, TOPIC_RECALL, window);
    receipt.accessed = window.exposed_at.map(|_| came);
    receipt
}

fn source_for(kind: &str) -> &'static str {
    match kind {
        "card" => CARD_THREAD,
        "topic" => TOPIC_RECALL,
        _ => LESSON_ACTION,
    }
}

pub fn never_closed(kind: &str, window: &Window) -> Receipt {
    Receipt::unsettled(Unsettled::NoCapture, source_for(kind), window)
}

pub fn nothing_to_check(kind: &str, window: &Window) -> Receipt {
    Receipt::unsettled(Unsettled::NoCheckableAction, source_for(kind), window)
}

#[cfg(test)]
#[path = "settle_tests.rs"]
mod tests;
