use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use super::*;

const BEFORE: &str = "one\ntwo\nthree\n";

fn edit(session: i64, tool_use_id: i64, old: &str, new: &str) -> EditCall {
    let at = DateTime::<Utc>::UNIX_EPOCH + Duration::seconds(tool_use_id);
    EditCall {
        session_id: session,
        tool_use_id,
        tool_name: "Edit".to_owned(),
        at,
        ran_from: at,
        ran_to: None,
        failed: Some(false),
        input: Some(json!({ "old_string": old, "new_string": new })),
    }
}

fn three_edits() -> [EditCall; 3] {
    [
        edit(7, 71, "one", "ONE"),
        edit(7, 72, "two", "TWO"),
        edit(7, 73, "three", "THREE"),
    ]
}

#[test]
fn every_step_of_several_edits_in_one_reply_is_explained_by_the_edits_it_holds() {
    let steps = [
        (BEFORE, "ONE\ntwo\nthree\n", 71),
        ("ONE\ntwo\nthree\n", "ONE\nTWO\nthree\n", 72),
        ("ONE\nTWO\nthree\n", "ONE\nTWO\nTHREE\n", 73),
        (BEFORE, "ONE\nTWO\nTHREE\n", 73),
    ];
    for (before, after, tool_use_id) in steps {
        let wrote = only_editor(&three_edits(), (Some(before), after));
        let expected = Wrote {
            session: 7,
            tool_use_id,
        };
        assert_eq!(wrote, Some(expected), "{after}");
    }
}

#[test]
fn a_change_with_anything_else_in_it_has_no_whole_author() {
    let more = "ONE\ntwo\nthree\nfour\n";
    assert_eq!(only_editor(&three_edits(), (Some(BEFORE), more)), None);
}

#[test]
fn an_edit_that_failed_or_is_not_known_to_have_worked_explains_nothing() {
    for failed in [Some(true), None] {
        let call = EditCall {
            failed,
            ..edit(7, 71, "one", "ONE")
        };
        let after = "ONE\ntwo\nthree\n";
        assert_eq!(only_editor(&[call], (Some(BEFORE), after)), None);
    }
}

#[test]
fn the_same_edit_by_two_sessions_names_neither() {
    let both = [edit(7, 71, "one", "ONE"), edit(8, 81, "one", "ONE")];
    let after = "ONE\ntwo\nthree\n";
    assert_eq!(only_editor(&both, (Some(BEFORE), after)), None);
}
