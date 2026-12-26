use super::*;

fn row(reference: Option<&str>, kind: &str, id: &str) -> Row {
    Row {
        reference: reference.map(str::to_owned),
        kind: kind.to_owned(),
        id: id.to_owned(),
    }
}

fn pairs(sources: &[SourceRef]) -> Vec<(&str, &str)> {
    sources.iter().map(|s| (s.kind, s.id.as_str())).collect()
}

#[test]
fn every_result_is_named_by_the_rows_behind_it_and_the_rest_as_documents() {
    let references = ["mail:a", "thread:b", "artifact:9", "work_thread:tides"].map(str::to_owned);
    let rows = [
        row(None, "session", "3"),
        row(None, "turn", "40"),
        row(Some("mail:a"), "message", "a"),
        row(Some("thread:b"), "message", "a"),
        row(Some("thread:b"), "message", "c"),
    ];
    assert_eq!(asked_in(&rows), Some(3));
    assert_eq!(
        pairs(&named(&references, &rows)),
        [
            ("message", "a"),
            ("message", "c"),
            ("turn", "40"),
            ("document", "artifact:9"),
            ("document", "work_thread:tides"),
        ]
    );
}

#[test]
fn a_result_whose_session_is_known_does_not_say_who_searched() {
    let rows = [row(Some("session:x"), "session", "8")];
    assert_eq!(asked_in(&rows), None);
}

#[test]
fn a_session_that_searched_is_named_as_a_whole_only_when_its_turn_is_unknown() {
    let asker = row(None, "session", "3");
    assert_eq!(
        pairs(&named(&[], std::slice::from_ref(&asker))),
        [("session", "3")]
    );
    let with_a_turn = [asker, row(None, "turn", "40")];
    assert_eq!(pairs(&named(&[], &with_a_turn)), [("turn", "40")]);
    let its_own_overview = [
        row(None, "session", "3"),
        row(None, "turn", "40"),
        row(Some("session:x"), "session", "3"),
    ];
    assert_eq!(
        pairs(&named(&[], &its_own_overview)),
        [("session", "3"), ("turn", "40")]
    );
}
