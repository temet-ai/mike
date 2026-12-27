use chrono::{DateTime, Duration, Utc};

use super::{CarriedOutRow, of_carried_out};

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn reply(said: &str) -> CarriedOutRow {
    CarriedOutRow {
        reply_id: 12,
        session_id: 3,
        decided_at: at(12),
        next_prompt: said.to_owned(),
        turn_id: 11,
        user_prompt: "fix the header".to_owned(),
        closing_reply: Some("The header is fixed.".to_owned()),
        landed_by: None,
        landed_at: None,
        undone_by: None,
        undone_at: None,
        reworked_by: None,
        reworked_at: None,
        group_key: "session:3".to_owned(),
    }
}

fn label(row: &CarriedOutRow) -> Option<(String, String)> {
    of_carried_out(row).map(|example| (example.target, example.source_key))
}

fn is(label: &str, tool_use: &str) -> Option<(String, String)> {
    Some((label.to_owned(), tool_use.to_owned()))
}

#[test]
fn of_carried_out_needs_the_words_and_the_act_to_agree() {
    let landed = |said| CarriedOutRow {
        landed_by: Some(70),
        landed_at: Some(at(15)),
        ..reply(said)
    };
    let undone = |said| CarriedOutRow {
        undone_by: Some(71),
        undone_at: Some(at(15)),
        ..reply(said)
    };
    let reworked = |said| CarriedOutRow {
        reworked_by: Some(72),
        reworked_at: Some(at(15)),
        ..reply(said)
    };
    assert_eq!(
        label(&landed("okay merge it")),
        is("accepted", "tool_use:70")
    );
    assert_eq!(
        label(&undone("revert that")),
        is("corrected", "tool_use:71")
    );
    assert_eq!(
        label(&reworked("the header is still broken")),
        is("corrected", "tool_use:72")
    );
    for row in [
        landed("what is left?"),
        landed("why did you not merge it"),
        undone("now do the footer"),
        reworked("now do the footer"),
        reply("okay merge it"),
    ] {
        assert_eq!(label(&row), None, "{}", row.next_prompt);
    }
}

#[test]
fn of_carried_out_names_what_it_was_made_from_and_when_it_was_known() {
    let row = CarriedOutRow {
        landed_by: Some(70),
        landed_at: Some(at(15)),
        ..reply("merge it")
    };
    let found = of_carried_out(&row);
    assert_eq!(
        found.as_ref().map(|e| (e.decided_at, e.available_at)),
        Some((at(12), at(15)))
    );
    assert_eq!(
        found
            .as_ref()
            .map(|e| (e.item_key.as_str(), e.axis.as_str())),
        Some(("turn:11", "turn_*"))
    );
    let ask = found.and_then(|e| e.ask).unwrap_or_default();
    assert_eq!(ask["origins"].as_array().map(Vec::len), Some(4));
}
