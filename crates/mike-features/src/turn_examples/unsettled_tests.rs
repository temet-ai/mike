use super::{MOST_SHOWN, unsettled};
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::{Call, CallResult};

fn ran(command: &str, output: &str) -> Call {
    Call {
        use_id: 1,
        tool_name: "Bash".to_owned(),
        command: Some(command.to_owned()),
        result: Some(CallResult {
            text: output.to_owned(),
            is_error: false,
        }),
        ..Call::default()
    }
}

#[test]
fn only_the_calls_that_leave_the_question_open_are_shown_without_their_text() {
    let calls = [
        ran("ls", "a.rs"),
        ran("cargo test", "ok"),
        ran(
            "KEY=abc ./ship.sh --to prod.example",
            "sent to prod.example",
        ),
    ];
    let shipment = unsettled(&calls, Fact::Shipment);
    assert_eq!(
        shipment,
        serde_json::json!({
            "earlier_calls_not_shown": 0,
            "calls": [{ "tool": "Bash", "program": "ship.sh", "ended": "finished" }],
        })
    );
}

#[test]
fn a_long_turn_shows_its_last_calls_and_says_how_many_came_before() {
    let calls = vec![ran("./ship.sh", "done"); MOST_SHOWN + 3];
    let shown = unsettled(&calls, Fact::Shipment);
    assert_eq!(shown["earlier_calls_not_shown"], 3);
    assert_eq!(shown["calls"].as_array().map(Vec::len), Some(MOST_SHOWN));
}
