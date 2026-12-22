use std::sync::Mutex;

use super::compare::{Pair, Report, Tally, calls_needed, compare, lines};
use super::jev::{Jev, Reply};
use super::stub_tests::{Mode, Stub, turn_judge_ready};
use crate::llm::decisions::DecisionRequest;
use crate::store::persistence::decisions_replay::JudgeTexts;

const FIRST: &str = "I fixed the parser.";
const SECOND: &str = "Say if the format is wrong.";

fn pair(blocks: &[&str]) -> Pair {
    Pair {
        ready: turn_judge_ready("corrected", Some("no, that is still broken")),
        texts: JudgeTexts {
            turn_id: 5,
            run_together: blocks.concat(),
            apart: blocks.join("\n\n"),
        },
    }
}

struct RightWhenApart {
    read: Mutex<Vec<String>>,
}

impl Jev for RightWhenApart {
    fn model(&self) -> &str {
        "stub-jev"
    }

    async fn ask(&self, request: &DecisionRequest) -> Reply {
        let text = request.state["assistant_turn_end"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let noul = if text.contains("\n\n") { 0.9 } else { 0.1 };
        if let Ok(mut read) = self.read.lock() {
            read.push(text);
        }
        Stub::new(Mode::Answer(noul)).ask(request).await
    }
}

#[tokio::test]
async fn compare_asks_twice_only_where_the_judge_reads_something_else() {
    let jev = RightWhenApart {
        read: Mutex::new(Vec::new()),
    };
    let mut pairs = vec![pair(&[FIRST, SECOND]), pair(&[FIRST])];
    assert_eq!(calls_needed(&mut pairs), 3);

    let report = compare(&mut pairs, &jev).await;

    let read = jev.read.lock().map(|r| r.clone()).unwrap_or_default();
    assert_eq!(
        read,
        vec![
            format!("{FIRST}{SECOND}"),
            format!("{FIRST}\n\n{SECOND}"),
            FIRST.to_owned()
        ]
    );
    assert_eq!((report.turns, report.changed, report.calls), (2, 1, 3));
    assert_eq!(
        report.reaction,
        Tally {
            turns: 2,
            before: 0,
            after: 1,
            gained: 1,
            lost: 0
        }
    );
    assert!(!report.stopped);
}

#[tokio::test]
async fn compare_stops_when_the_model_service_refuses() {
    let stub = Stub::new(Mode::Stop);
    let report = compare(&mut [pair(&[FIRST]), pair(&[FIRST])], &stub).await;
    assert_eq!(stub.calls(), 1);
    assert!(report.stopped);
    assert_eq!(report.turns, 0);
}

#[tokio::test]
async fn compare_counts_a_turn_without_an_answer_and_stops_after_ten_in_a_row() {
    let stub = Stub::new(Mode::Fail);
    let mut pairs: Vec<Pair> = (0..12).map(|_| pair(&[FIRST, SECOND])).collect();
    let report = compare(&mut pairs, &stub).await;
    assert_eq!((report.unanswered, report.turns), (10, 0));
    assert_eq!(stub.calls(), 10, "a failed first reading asks no second");
    assert!(report.stopped);
}

#[tokio::test]
async fn compare_prints_figures_and_no_session_text() {
    let jev = RightWhenApart {
        read: Mutex::new(Vec::new()),
    };
    let mut pairs = vec![pair(&[FIRST, SECOND])];
    let report = compare(&mut pairs, &jev).await;
    let printed = lines(&report).join("\n");
    assert!(
        printed.contains("run together  0.000  blocks apart  1.000"),
        "{printed}"
    );
    for text in [FIRST, SECOND, "fix the parser", "still broken"] {
        assert!(!printed.contains(text), "{printed}");
        assert!(!format!("{pairs:?}").contains(text));
    }
    assert!(lines(&Report::default()).join("\n").contains("n/a"));
}
