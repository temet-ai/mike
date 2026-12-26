use std::sync::Mutex;

use serde_json::json;

use super::jev::{Jev, Reply, Source};
use super::kept::Keeps;
use super::lesson_supply::{Supply, replay};
use super::lesson_supply_counts::Row;
use super::stub_tests::{Mode, Stub, at};
use crate::llm::decisions::DecisionRequest;

struct Noting {
    stub: Stub,
    tasks: Mutex<Vec<String>>,
}

impl Noting {
    fn new() -> Self {
        Self {
            stub: Stub::new(Mode::Answer(0.9)),
            tasks: Mutex::new(Vec::new()),
        }
    }

    fn tasks(&self) -> Vec<String> {
        self.tasks
            .lock()
            .map(|tasks| tasks.clone())
            .unwrap_or_default()
    }
}

impl Jev for Noting {
    fn model(&self) -> &str {
        self.stub.model()
    }

    async fn ask(&self, source: Source, request: &DecisionRequest) -> Reply {
        let task = request.state["task"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let fails = task.contains("no answer comes");
        let unmet = task.contains("outside");
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.push(task);
        }
        if fails {
            return Reply::Failed("timeout".to_owned());
        }
        if unmet {
            return Stub::new(Mode::Answer(0.1)).ask(source, request).await;
        }
        self.stub.ask(source, request).await
    }
}

fn supply(lesson_id: i64, verdict: &str, task: &str) -> Supply {
    Supply {
        item_id: lesson_id,
        session_id: 1,
        lesson_id,
        supplied_at: at(),
        item_text: "On a release build, check the packaged binary.".to_owned(),
        kind: "correction".to_owned(),
        project_path: "/srv/mike".to_owned(),
        verdict: verdict.to_owned(),
        by_review: false,
        user_prompt: None,
        record_id: Some(1),
        state: Some(json!({ "task": task })),
    }
}

fn end(text: &str) -> String {
    let skip = text.chars().count().saturating_sub(1_500);
    text.chars().skip(skip).collect()
}

#[tokio::test]
async fn lesson_supply_replay_counts_keep_long_and_unasked_pairs_in_both_totals() {
    let long = format!("START of a long brief {} END", "x".repeat(4_000));
    let from_its_turn = Supply {
        user_prompt: Some(long.clone()),
        ..supply(1, "used", &end(&long))
    };
    let wrapped = Supply {
        user_prompt: Some(format!(
            "Another Claude session sent a message:\n{long}\n\nThis came from another session."
        )),
        ..supply(10, "used", &end(&long))
    };
    let complete = supply(2, "used", &"y".repeat(1_499));
    let another_turn = Supply {
        user_prompt: Some("something else".to_owned()),
        ..supply(3, "used", &end(&long))
    };
    let unrecorded = Supply {
        state: None,
        record_id: None,
        ..supply(4, "not_applicable", "")
    };
    let failed = supply(5, "not_applicable", "no answer comes");
    let one_of_two = [
        supply(6, "not_applicable", "outside the release"),
        supply(6, "not_applicable", "the release build"),
    ];
    let left_out = [
        supply(7, "not_applicable", "outside the release"),
        supply(7, "not_applicable", "outside again"),
    ];
    let plain_rule = Supply {
        item_text: "Never run cargo clean.".to_owned(),
        ..supply(8, "used", "the release build")
    };
    let ignored = supply(9, "ignored", "the release build");
    let supplies = [
        from_its_turn,
        wrapped,
        complete,
        another_turn,
        unrecorded,
        failed,
    ]
    .into_iter()
    .chain(one_of_two)
    .chain(left_out)
    .chain([plain_rule, ignored])
    .collect();

    let jev = Noting::new();
    let (report, lines) = replay(supplies, &jev, Keeps::Digest).await;

    assert_eq!(
        report.used,
        Row {
            total: 4,
            given: 3,
            not_asked: [("its long prompt is not in its turn", 1)].into(),
            ..Row::default()
        }
    );
    assert_eq!(
        report.not_applicable,
        Row {
            total: 4,
            given: 1,
            left_out: 1,
            failed: 1,
            not_asked: [("no recorded call names it", 1)].into(),
        }
    );
    assert_eq!(report.others, 1);
    assert!((report.left_out_of_not_applicable() - 0.25).abs() < f64::EPSILON);
    assert!((report.given_of_used() - 0.75).abs() < f64::EPSILON);
    let tasks = jev.tasks();
    let long_tasks = tasks
        .iter()
        .filter(|task| task.starts_with("START") && task.ends_with("END"));
    assert_eq!(
        long_tasks.count(),
        2,
        "asked with their start and their end"
    );
    assert!(tasks.contains(&"y".repeat(1_499)));
    assert_eq!(lines.len(), 10, "one line for each supply looked at");
    let written = serde_json::Value::Array(lines).to_string();
    for text in ["release build", "START", "cargo clean"] {
        assert!(!written.contains(text), "{text}");
    }
}

#[tokio::test]
async fn lesson_supply_replay_counts_a_pair_once_and_as_used_when_any_supply_was() {
    let supplies = vec![
        supply(1, "not_applicable", "outside the release"),
        supply(1, "used", "the release build"),
        supply(1, "used", "outside the release"),
    ];
    let (report, _) = replay(supplies, &Noting::new(), Keeps::Digest).await;
    assert_eq!((report.used.total, report.used.given), (1, 1));
    assert_eq!(report.not_applicable.total, 0);
}

#[tokio::test]
async fn lesson_supply_replay_counts_pairs_not_reached_after_a_stop_as_unconfirmed() {
    let supplies = (1..=12)
        .map(|n| supply(n, "used", "the release build"))
        .collect();
    let failing = Stub::new(Mode::Fail);
    let (report, _) = replay(supplies, &failing, Keeps::Digest).await;
    assert_eq!(failing.calls(), 10);
    assert_eq!((report.used.total, report.used.failed), (12, 12));
    assert!(
        report
            .to_string()
            .contains("stopped early: 10 calls in a row failed")
    );
}
