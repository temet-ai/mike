use super::*;

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn stated(parent: Option<u128>, received: &[(u128, i64)], last_sent: Option<i64>) -> StatedReply {
    StatedReply {
        message_uuid: Uuid::from_u128(99),
        queued_at: at(500),
        body: "The parser is fixed.".to_owned(),
        from_session_id: 7,
        group_key: "session:7".to_owned(),
        parent: parent.map(Uuid::from_u128),
        source_key: "tool_use:5".to_owned(),
        stated_by: "sender".to_owned(),
        last_sent_at: last_sent.map(at),
        received: sqlx::types::Json(
            received
                .iter()
                .map(|(id, minutes)| Received {
                    id: Uuid::from_u128(*id),
                    queued_at: at(*minutes),
                    body: "Please fix the parser".to_owned(),
                })
                .collect(),
        ),
    }
}

#[test]
fn the_parent_the_sender_named_is_the_target_and_what_mike_would_apply_can_be_asked() {
    let found = example(&stated(Some(1), &[(1, 100), (2, 200)], Some(150)));
    let Some(found) = found else {
        panic!("no example");
    };
    assert_eq!((found.axis.as_str(), found.target.as_str()), (WHICH, "m1"));
    assert_eq!(
        (found.source.as_str(), &found.incumbent),
        (EXPLICIT_PARENT, &None)
    );
    let ask = found.ask.unwrap_or_default();
    let applied = super::super::effective(&std::collections::BTreeMap::new(), &ask);
    assert_eq!(applied.as_deref(), Some("m2"), "code links the newest");
    assert_eq!(found.features["opt/m1/after_last_sent"], 0.0);
    assert_eq!(found.features["opt/m2/after_last_sent"], 1.0);
}

#[test]
fn a_parent_that_was_not_offered_or_was_the_only_one_is_no_example() {
    assert_eq!(example(&stated(Some(9), &[(1, 100), (2, 200)], None)), None);
    assert_eq!(example(&stated(Some(1), &[(1, 100)], None)), None);
}

#[test]
fn a_new_subject_is_kept_apart_from_what_a_fit_may_use() {
    let found = example(&stated(None, &[(1, 100)], None));
    let found = found.map(|one| (one.axis, one.source, one.target));
    let expected = (WHICH.to_owned(), NEW_SUBJECT.to_owned(), "none".to_owned());
    assert_eq!(found, Some(expected));
}

#[test]
fn a_message_picked_with_the_reply_action_is_a_source_of_its_own() {
    let picked = StatedReply {
        stated_by: REPLY_ACTION.to_owned(),
        ..stated(Some(1), &[(1, 100), (2, 200)], None)
    };
    let found = example(&picked).map(|one| (one.source, one.writer, one.target));
    let expected = (REPLY_ACTION, "session", "m1");
    let expected = (
        expected.0.to_owned(),
        expected.1.to_owned(),
        expected.2.to_owned(),
    );
    assert_eq!(found, Some(expected));
}
