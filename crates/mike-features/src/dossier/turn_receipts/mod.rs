pub mod codex;
mod documents;
pub mod effect;
mod output;
mod saved;
mod status;
pub mod steps;
mod within;

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use effect::{Effect, May, ShipKind, edits_the_tree, tool_effect, writes_the_tree};
use status::{Place, was_not_ended_before, was_reached};
use steps::{Join, Step, steps};

pub const EXTRACTOR: &str = "turn_receipts_v1";

const REJECTED: &str = "The user doesn't want to proceed with this tool use";
const EXIT_CODE: &str = "Exit code ";
const IN_BACKGROUND: &str = "Command running in background";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallResult {
    pub text: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitEvent {
    pub id: i64,
    pub kind: ShipKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Call {
    pub use_id: i64,
    pub tool_name: String,
    pub file_path: Option<String>,
    pub command: Option<String>,
    pub hides_its_exit_code: bool,
    pub result: Option<CallResult>,
    pub git_events: Vec<GitEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckResult {
    Passed,
    Failed,
    Hidden,
}

impl CheckResult {
    pub fn code(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Hidden => "hidden",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    ExitCode,
    SavedStatus,
    Output,
}

impl Proof {
    pub fn code(self) -> &'static str {
        match self {
            Self::ExitCode => "exit_code",
            Self::SavedStatus => "saved_status",
            Self::Output => "output",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReceipt {
    pub use_id: i64,
    pub kind: &'static str,
    pub result: CheckResult,
    pub proven_by: Option<Proof>,
    pub after_change_by: Option<i64>,
    pub changed_after: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShipReceipt {
    pub use_id: i64,
    pub kind: ShipKind,
    pub git_event: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    Happened,
    DidNot,
    Unknown(&'static str),
}

impl Settled {
    pub fn known(self) -> Option<bool> {
        match self {
            Self::Happened => Some(true),
            Self::DidNot => Some(false),
            Self::Unknown(_) => None,
        }
    }

    pub fn why_unknown(self) -> Option<&'static str> {
        match self {
            Self::Unknown(why) => Some(why),
            _ => None,
        }
    }
}

pub const UNKNOWN_COMMAND: &str = "ran_something_mike_does_not_recognise";
pub const NO_RESULT: &str = "no_result_before_the_stop";
pub const RESULT_UNCLEAR: &str = "result_does_not_say";
pub const CALLS_MISSING: &str = "tool_calls_not_captured";
pub const NOT_LOADED: &str = "receipts_not_read";

#[derive(Debug, Clone, Copy)]
pub struct EffectsOf {
    pub step: fn(&Call, &Step) -> Effect,
    pub tool: fn(&Call) -> Effect,
}

const AS_THE_JUDGE_READS: EffectsOf = EffectsOf {
    step: |_, step| effect::effect(step),
    tool: |call| tool_effect(&call.tool_name, call.file_path.as_deref()),
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipts {
    pub check: Option<CheckReceipt>,
    pub ships: Vec<ShipReceipt>,
    pub checked: Settled,
    pub shipped: Settled,
}

impl Default for Receipts {
    fn default() -> Self {
        Self::not_read()
    }
}

impl Receipts {
    pub fn not_read() -> Self {
        Self {
            check: None,
            ships: Vec::new(),
            checked: Settled::Unknown(NOT_LOADED),
            shipped: Settled::Unknown(NOT_LOADED),
        }
    }

    pub fn of(calls: &[Call], calls_made: usize) -> Self {
        Self::read(calls, calls_made, AS_THE_JUDGE_READS)
    }

    pub fn read(calls: &[Call], calls_made: usize, effects: EffectsOf) -> Self {
        let mut found = Found::default();
        for call in calls {
            found.add(call, effects);
        }
        found.settle(calls.len() >= calls_made)
    }

    pub fn passed_on_the_final_state(&self) -> bool {
        self.check
            .as_ref()
            .is_some_and(|check| check.result == CheckResult::Passed && !check.changed_after)
    }

    pub fn json(&self) -> Value {
        json!({
            "extractor": EXTRACTOR,
            "check": {
                "happened": self.checked.known(),
                "why_unknown": self.checked.why_unknown(),
                "tool_use_id": self.check.as_ref().map(|c| c.use_id),
                "kind": self.check.as_ref().map(|c| c.kind),
                "result": self.check.as_ref().map(|c| c.result.code()),
                "proven_by": self.check.as_ref().and_then(|c| c.proven_by).map(Proof::code),
                "after_change_by_tool_use_id": self.check.as_ref().and_then(|c| c.after_change_by),
                "changed_after": self.check.as_ref().map(|c| c.changed_after),
            },
            "shipment": {
                "happened": self.shipped.known(),
                "why_unknown": self.shipped.why_unknown(),
                "receipts": self.ships.iter().map(|ship| json!({
                    "tool_use_id": ship.use_id,
                    "kind": ship.kind.code(),
                    "change_event_id": ship.git_event,
                })).collect::<Vec<_>>(),
            },
        })
    }
}

#[derive(Debug, Default)]
struct Found {
    last_change_by: Option<i64>,
    check: Option<CheckReceipt>,
    ships: Vec<ShipReceipt>,
    check_open: Option<&'static str>,
    ship_open: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ran {
    Passed,
    Failed,
    Hidden,
    No,
    Unsure,
}

impl Found {
    fn add(&mut self, call: &Call, effects: EffectsOf) {
        match &call.command {
            Some(command) => self.add_command(call, command, effects.step),
            None => self.add_tool(call, (effects.tool)(call)),
        }
        for event in &call.git_events {
            self.add_git_event(call.use_id, *event);
        }
    }

    fn add_tool(&mut self, call: &Call, effect: Effect) {
        if edits_the_tree(&call.tool_name) && call.result.as_ref().is_some_and(|r| !r.is_error) {
            self.tree_changed(call.use_id, call.file_path.as_deref());
        }
        self.open(effect, UNKNOWN_COMMAND);
    }

    fn tree_changed(&mut self, use_id: i64, path: Option<&str>) {
        if path.is_some_and(is_a_note) {
            return;
        }
        self.last_change_by = Some(use_id);
        if let Some(check) = &mut self.check {
            check.changed_after = true;
        }
    }

    fn open(&mut self, effect: Effect, why: &'static str) {
        if effect.check != May::No {
            self.check_open.get_or_insert(why);
        }
        if effect.ship != May::No {
            self.ship_open.get_or_insert(why);
        }
    }

    fn add_command(&mut self, call: &Call, command: &str, effect_of: fn(&Call, &Step) -> Effect) {
        let Some(steps) = steps(command) else {
            self.check_open.get_or_insert(UNKNOWN_COMMAND);
            self.ship_open.get_or_insert(UNKNOWN_COMMAND);
            return;
        };
        for (at, step) in steps.iter().enumerate() {
            for inner in step.all_within() {
                self.open(effect_of(call, inner), UNKNOWN_COMMAND);
            }
            let effect = effect_of(call, step);
            let ran = match ran(&steps, at, call.result.as_ref()) {
                Ran::Passed if call.hides_its_exit_code => Ran::Hidden,
                other => other,
            };
            if writes_the_tree(step) && ran != Ran::No {
                self.tree_changed(call.use_id, None);
            }
            match effect.check {
                May::Yes => self.add_check(call, effect, proven(call, (command, &steps), at, ran)),
                May::Unsure => {
                    self.check_open.get_or_insert(UNKNOWN_COMMAND);
                }
                May::No => {}
            }
            match effect.ship_kind.filter(|_| effect.ship == May::Yes) {
                Some(kind) => self.add_ship(call, kind, ran),
                None if effect.ship == May::Unsure => {
                    self.ship_open.get_or_insert(UNKNOWN_COMMAND);
                }
                None => {}
            }
        }
    }

    fn add_check(&mut self, call: &Call, effect: Effect, (ran, proven_by): (Ran, Option<Proof>)) {
        let result = match ran {
            Ran::Passed => CheckResult::Passed,
            Ran::Failed => CheckResult::Failed,
            Ran::Hidden => CheckResult::Hidden,
            Ran::No => return,
            Ran::Unsure => {
                self.check_open.get_or_insert(unclear(call));
                return;
            }
        };
        self.check = Some(CheckReceipt {
            use_id: call.use_id,
            kind: effect.check_kind.unwrap_or("check"),
            result,
            proven_by,
            after_change_by: self.last_change_by,
            changed_after: false,
        });
    }

    fn add_ship(&mut self, call: &Call, kind: ShipKind, ran: Ran) {
        let said = call
            .result
            .as_ref()
            .and_then(|result| said_by_output(kind, &result.text));
        match (said, ran) {
            (Some(true), _) | (None, Ran::Passed) => self.ships.push(ShipReceipt {
                use_id: call.use_id,
                kind,
                git_event: None,
            }),
            (Some(false), _) | (None, Ran::Failed | Ran::No) => {}
            (None, Ran::Hidden | Ran::Unsure) => {
                self.ship_open.get_or_insert(unclear(call));
            }
        }
    }

    fn add_git_event(&mut self, use_id: i64, event: GitEvent) {
        let known = self.ships.iter_mut().find(|ship| {
            ship.use_id == use_id && ship.kind == event.kind && ship.git_event.is_none()
        });
        match known {
            Some(ship) => ship.git_event = Some(event.id),
            None => self.ships.push(ShipReceipt {
                use_id,
                kind: event.kind,
                git_event: Some(event.id),
            }),
        }
    }

    fn settle(self, all_captured: bool) -> Receipts {
        let settled = |happened: bool, open: Option<&'static str>| match (happened, open) {
            (true, _) => Settled::Happened,
            (false, Some(why)) => Settled::Unknown(why),
            (false, None) if all_captured => Settled::DidNot,
            (false, None) => Settled::Unknown(CALLS_MISSING),
        };
        Receipts {
            checked: settled(self.check.is_some(), self.check_open),
            shipped: settled(!self.ships.is_empty(), self.ship_open),
            check: self.check,
            ships: self.ships,
        }
    }
}

fn is_a_note(path: &str) -> bool {
    path.ends_with(".md")
        || path.ends_with(".txt")
        || ["/tmp/", "/scratchpad/", "/.claude/"]
            .iter()
            .any(|place| path.contains(place))
}

fn unclear(call: &Call) -> &'static str {
    match &call.result {
        Some(result) if !result.text.starts_with(IN_BACKGROUND) => RESULT_UNCLEAR,
        _ => NO_RESULT,
    }
}

fn has_an_exit_code(result: &CallResult) -> bool {
    result.is_error && result.text.lines().any(|line| line.starts_with(EXIT_CODE))
}

fn proven(
    call: &Call,
    (command, steps): (&str, &[Step]),
    at: usize,
    ran: Ran,
) -> (Ran, Option<Proof>) {
    let is_background = steps[at].join == Some(Join::Background);
    let result = call
        .result
        .as_ref()
        .filter(|result| !is_background && !result.text.starts_with(IN_BACKGROUND));
    let (Ran::Hidden | Ran::Unsure, Some(result)) = (ran, result) else {
        let proof = matches!(ran, Ran::Passed | Ran::Failed).then_some(Proof::ExitCode);
        return (ran, proof);
    };
    let said = |passed: bool| if passed { Ran::Passed } else { Ran::Failed };
    let ended_well = match result.is_error {
        _ if call.hides_its_exit_code => None,
        true => has_an_exit_code(result).then_some(false),
        false => Some(true),
    };
    let shown = (result.text.as_str(), ended_well);
    let saved = saved::says_it_passed(command, (steps, at), shown);
    let printed = output::says_it_passed(steps, at, &result.text);
    match (saved, printed) {
        (Some(saved), Some(printed)) if saved != printed => (ran, None),
        (Some(saved), _) => (said(saved), Some(Proof::SavedStatus)),
        (None, Some(printed)) => (said(printed), Some(Proof::Output)),
        (None, None) => (ran, None),
    }
}

fn ran(steps: &[Step], at: usize, result: Option<&CallResult>) -> Ran {
    let Some(result) = result else {
        return Ran::Unsure;
    };
    if result.text.starts_with(REJECTED) {
        return Ran::No;
    }
    if result.text.starts_with(IN_BACKGROUND) || steps[at].join == Some(Join::Background) {
        return Ran::Unsure;
    }
    let place = Place::of(steps, at);
    let reached = was_reached(steps, at, result.is_error);
    if !result.is_error && was_not_ended_before(&steps[..at], true) && place.success_is_its_own() {
        return Ran::Passed;
    }
    if reached && place.failure_is_its_own() && has_an_exit_code(result) {
        return Ran::Failed;
    }
    if result.is_error && !has_an_exit_code(result) {
        return Ran::Unsure;
    }
    if reached || (!result.is_error && place.success_ran_it()) {
        return Ran::Hidden;
    }
    Ran::Unsure
}

struct Marks {
    done: Regex,
    refused: Regex,
}

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid receipt pattern {text:?}: {e}"),
    }
}

static COMMITTED: LazyLock<Marks> = LazyLock::new(|| Marks {
    done: pattern(r"(?m)^\[[^\]\n]+ [0-9a-f]{7,40}\]"),
    refused: pattern(
        r"(?m)^(nothing to commit|no changes added|nothing added to commit|fatal:|error:)",
    ),
});

static PUSHED: LazyLock<Marks> = LazyLock::new(|| Marks {
    done: pattern(
        r"(?m)^\s*[*+ ]?\s*(\[new branch\]|\[new tag\]|[0-9a-f]{7,40}\.\.\.?[0-9a-f]{7,40})\s.*->",
    ),
    refused: pattern(
        r"(?m)(\[rejected\]|\[remote rejected\]|^fatal:|^error: failed to push|^Everything up-to-date)",
    ),
});

static OPENED: LazyLock<Marks> = LazyLock::new(|| Marks {
    done: pattern(r"https?://\S+/(pull|merge_requests)/\d+"),
    refused: pattern(r"(?m)(^pull request create failed|already exists|^GraphQL:|^error:|^fatal:)"),
});

pub(crate) fn said_by_output(kind: ShipKind, output: &str) -> Option<bool> {
    let marks = match kind {
        ShipKind::Commit => &COMMITTED,
        ShipKind::Push => &PUSHED,
        ShipKind::PullRequest => &OPENED,
        ShipKind::Merge | ShipKind::Release | ShipKind::Deploy => return None,
    };
    if marks.done.is_match(output) {
        return Some(true);
    }
    marks.refused.is_match(output).then_some(false)
}

#[cfg(test)]
mod tests;
