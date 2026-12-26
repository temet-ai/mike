use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::example::{Case, Found, ask_of, fleet_group};
use super::features::{Features, says_any, text};
use crate::launch::fleet::decisions::effort::{Label, label_by_tools, questions, state};
use crate::store::persistence::fleet::effort::Unlabelled;
use crate::store::persistence::fleet::learned::StepRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const LANDED: &str = "fleet_step_landed_v1";
pub const RELEASED: &str = "fleet_step_released_v1";
pub const AXIS: &str = "step_*";

const BUILDS: [&str; 6] = ["cargo", "nextest", "pnpm", "npm ", "pytest", "make "];
const READS: [&str; 6] = ["cat ", "sed -n", "rg ", "grep", "git diff", "git show"];
const WRITES: [&str; 5] = ["cat >", "python3 -", "sed -i", "tee ", "git add"];
const SLEEPS: [&str; 4] = ["sleep", "while ", "until ", "seq "];
const FLEET: [&str; 5] = [
    "fleet_",
    "mailbox",
    "send_mail",
    "session_message",
    "session_note",
];

pub fn features(step: &Value) -> Features {
    let calls = text(step, "tool_calls");
    let names: Vec<&str> = calls
        .lines()
        .filter_map(|line| line.split(':').next())
        .collect();
    let has = |name: &str| names.iter().any(|n| n.trim() == name);
    let said = format!("{}\n{}", text(step, "prompt"), text(step, "response_text"));
    let seconds = step.get("tools_took_seconds").and_then(Value::as_i64);
    Features::default()
        .count("calls", names.len())
        .flag("edits", has("Edit") || has("Write") || has("MultiEdit"))
        .flag("reads_files", has("Read") || has("Grep") || has("Glob"))
        .flag("runs_bash", has("Bash"))
        .flag("dispatches", has("Agent") || has("Task"))
        .flag("builds", says_any(calls, &BUILDS))
        .flag("reads_by_shell", says_any(calls, &READS))
        .flag("writes_by_shell", says_any(calls, &WRITES))
        .flag("sleeps", says_any(calls, &SLEEPS))
        .flag("uses_the_fleet", says_any(calls, &FLEET))
        .flag("by_mail", text(step, "started_by") == "mail")
        .flag("by_operator", text(step, "started_by") == "operator")
        .flag("says_waits", says_any(&said, &["wait", "until"]))
        .count("seconds", seconds.unwrap_or(0).max(0) as usize)
        .flag("missing:seconds", seconds.is_none())
        .known(
            "own_check_running",
            step.get("a_check_of_this_seat_was_running")
                .and_then(Value::as_bool),
        )
}

pub fn by_question<'a>(
    state: &Value,
    keys: impl Iterator<Item = &'a String>,
) -> BTreeMap<String, Features> {
    let steps = state.get("steps").and_then(Value::as_array);
    keys.filter_map(|key| {
        let id: i64 = key.strip_prefix("step_")?.parse().ok()?;
        let step = steps?
            .iter()
            .find(|step| step.get("step").and_then(Value::as_i64) == Some(id))?;
        Some((key.clone(), features(step)))
    })
    .collect()
}

fn as_step(row: &StepRow) -> Unlabelled {
    Unlabelled {
        request_id: row.request_id,
        seat: row.seat.clone(),
        trigger: row.trigger.clone(),
        text: row.prompt.clone(),
        tools: row.tools.clone(),
        response: String::new(),
        seconds: row.seconds,
        own_check_running: row.own_check_running,
    }
}

type Proof = (String, DateTime<Utc>);

fn case(row: &StepRow, label: Label, (event, known_at): Proof) -> Case {
    let state = state(&[as_step(row)]);
    Case {
        axis: AXIS,
        item: format!("request:{}", row.request_id),
        group: fleet_group(&row.run_id),
        session_id: Some(row.session_id),
        decided_at: row.created_at,
        known_at,
        features: features(&state["steps"][0]),
        target: label.as_str().to_owned(),
        incumbent: None,
        ask: ask_of(&state, &questions(&[as_step(row)])),
        event,
    }
}

fn shown(row: &StepRow) -> (Option<Proof>, Option<Proof>) {
    let landed = row
        .commit_event
        .zip(row.committed_at)
        .map(|(id, at)| (format!("change_event:{id}"), at));
    let released = row
        .awaited_check
        .zip(row.check_ended_at)
        .map(|(id, at)| (format!("receipt:{id}"), at));
    (landed, released)
}

pub fn read(rows: &[StepRow], source: &str) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("steps with a commit or an ended check behind them");
        if label_by_tools(&row.tools).is_some() {
            found.count("left out: the tools settle it");
            continue;
        }
        match shown(row) {
            (Some(_), Some(_)) => found.count("open: the step both worked and waited"),
            (Some(landed), None) if source == LANDED => {
                found.settled(case(row, Label::Work, landed));
            }
            (None, Some(released)) if source == RELEASED => {
                found.settled(case(row, Label::Waiting, released));
            }
            _ => found.count("settled by the other source"),
        }
    }
    found
}

pub async fn find(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    source: &str,
) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().steps_since(since).await?, source))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn mixed() -> StepRow {
        StepRow {
            request_id: 4,
            run_id: "run".into(),
            seat: "worker-T1".into(),
            session_id: 2,
            trigger: "tool_result".into(),
            prompt: String::new(),
            created_at: at(100),
            tools: "Bash: python3 - <<'E'\nEdit: /srv/app/src/a.rs".into(),
            seconds: Some(4),
            own_check_running: false,
            commit_event: Some(7),
            committed_at: Some(at(500)),
            awaited_check: None,
            check_ended_at: None,
        }
    }

    #[test]
    fn a_step_whose_edit_landed_was_work() {
        let found = read(&[mixed()], LANDED);
        assert_eq!(found.cases[0].target, "work");
        let ask = found.cases[0].ask.clone().unwrap_or_default();
        assert!(ask["questions"].get("step_4").is_some());
        assert_eq!(found.cases[0].known_at, at(500));
        assert_eq!(found.cases[0].features.get("edits"), Some(1.0));
        assert!(read(&[mixed()], RELEASED).cases.is_empty());
    }

    #[test]
    fn a_step_that_ended_with_the_check_it_slept_on_was_waiting() {
        let slept = StepRow {
            tools: "Bash: for i in $(seq 9); do sleep 20; done".into(),
            commit_event: None,
            committed_at: None,
            awaited_check: Some(3),
            check_ended_at: Some(at(160)),
            ..mixed()
        };
        let found = read(&[slept], RELEASED);
        assert_eq!(found.cases[0].target, "waiting");
        assert_eq!(found.cases[0].event, "receipt:3");
    }

    #[test]
    fn a_step_the_rule_settles_or_that_did_both_teaches_nothing() {
        let plain = StepRow {
            tools: "Edit: /srv/app/src/a.rs".into(),
            ..mixed()
        };
        let both = StepRow {
            awaited_check: Some(3),
            check_ended_at: Some(at(160)),
            ..mixed()
        };
        assert!(read(&[plain, both], LANDED).cases.is_empty());
    }

    #[test]
    fn each_question_reads_its_own_step() {
        let steps = [as_step(&mixed())];
        let keys = ["step_4".to_owned(), "step_5".to_owned()];
        let known = by_question(&state(&steps), keys.iter());
        assert_eq!(known.len(), 1);
        assert_eq!(known["step_4"].get("runs_bash"), Some(1.0));
    }
}
