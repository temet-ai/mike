use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::example::{Case, Found, ask_of, fleet_group};
use super::features::{Features, says_any, text};
use crate::launch::fleet::decisions::effort::{Label, label_by_tools, questions, state};
use crate::store::persistence::fleet::effort::Unlabelled;
use crate::store::persistence::fleet::outcomes::StepOutcomeRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_step_outcome_v1";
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

fn as_step(row: &StepOutcomeRow) -> Unlabelled {
    Unlabelled {
        request_id: row.request_id,
        seat: row.seat.clone(),
        trigger: row.trigger.clone(),
        text: row.prompt.clone().unwrap_or_default(),
        tools: row.tools.clone().unwrap_or_default(),
        response: String::new(),
        seconds: row.seconds,
        own_check_running: row.own_check_running,
    }
}

type Proof = (Label, String, DateTime<Utc>);

fn proofs(row: &StepOutcomeRow) -> Vec<Proof> {
    let landed = row
        .commit_event
        .zip(row.committed_at)
        .map(|(id, at)| (Label::Work, format!("change_event:{id}"), at));
    let told = row
        .message_uuid
        .zip(row.told_at)
        .map(|(id, at)| (Label::Machinery, format!("message:{id}"), at));
    let released = row
        .awaited_check
        .zip(row.check_ended_at)
        .map(|(id, at)| (Label::Waiting, format!("receipt:{id}"), at));
    [landed, told, released].into_iter().flatten().collect()
}

fn case(row: &StepOutcomeRow, (label, event, known_at): Proof) -> Case {
    let step = [as_step(row)];
    let state = state(&step);
    Case {
        axis: AXIS,
        item: format!("request:{}", row.request_id),
        group: fleet_group(&row.run_id),
        session_id: Some(row.session_id),
        decided_at: row.created_at,
        known_at: known_at.max(row.created_at),
        features: features(&state["steps"][0]),
        target: label.as_str().to_owned(),
        incumbent: None,
        ask: ask_of(&state, &questions(&step)),
        event,
    }
}

pub fn read(rows: &[StepOutcomeRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("steps something came of");
        if label_by_tools(row.tools.as_deref().unwrap_or_default()).is_some() {
            found.count("left out: the tools settle it");
            continue;
        }
        let mut proofs = proofs(row);
        match (proofs.pop(), proofs.is_empty()) {
            (Some(proof), true) => found.settled(case(row, proof)),
            _ => found.count("open: the step did more than one kind of thing"),
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(
        &persist.fleet().steps_with_an_outcome_since(since).await?,
    ))
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn mixed() -> StepOutcomeRow {
        StepOutcomeRow {
            request_id: 4,
            run_id: "run".into(),
            seat: "worker-T1".into(),
            session_id: 2,
            trigger: "tool_result".into(),
            prompt: None,
            created_at: at(100),
            tools: Some("Bash: python3 - <<'E'\nEdit: /srv/app/src/a.rs".into()),
            seconds: Some(4),
            own_check_running: false,
            commit_event: Some(7),
            committed_at: Some(at(500)),
            message_uuid: None,
            told_at: None,
            awaited_check: None,
            check_ended_at: None,
        }
    }

    #[test]
    fn a_step_whose_file_landed_was_work() {
        let found = read(&[mixed()]);
        assert_eq!(found.cases[0].target, "work");
        let ask = found.cases[0].ask.clone().unwrap_or_default();
        assert!(ask["questions"].get("step_4").is_some());
        assert_eq!(found.cases[0].known_at, at(500));
        assert_eq!(found.cases[0].features.get("edits"), Some(1.0));
    }

    #[test]
    fn a_step_that_only_told_somebody_something_was_machinery() {
        let told = StepOutcomeRow {
            tools: Some("mcp__tether__send_mail: ".into()),
            commit_event: None,
            committed_at: None,
            message_uuid: Some(Uuid::from_u128(3)),
            told_at: Some(at(101)),
            ..mixed()
        };
        let found = read(&[told]);
        assert_eq!(found.cases[0].target, "machinery");
        let message = format!("message:{}", Uuid::from_u128(3));
        assert_eq!(found.cases[0].event, message);
    }

    #[test]
    fn a_step_that_ended_with_the_check_it_slept_on_was_waiting() {
        let slept = StepOutcomeRow {
            tools: Some("Bash: for i in $(seq 9); do sleep 20; done".into()),
            commit_event: None,
            committed_at: None,
            awaited_check: Some(3),
            check_ended_at: Some(at(160)),
            ..mixed()
        };
        let found = read(&[slept]);
        assert_eq!(found.cases[0].target, "waiting");
        assert_eq!(found.cases[0].event, "receipt:3");
    }

    #[test]
    fn a_step_the_rule_settles_or_that_did_two_things_teaches_nothing() {
        let plain = StepOutcomeRow {
            tools: Some("Edit: /srv/app/src/a.rs".into()),
            ..mixed()
        };
        let both = StepOutcomeRow {
            awaited_check: Some(3),
            check_ended_at: Some(at(160)),
            ..mixed()
        };
        assert!(read(&[plain, both]).cases.is_empty());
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
