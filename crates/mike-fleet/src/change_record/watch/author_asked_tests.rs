use super::*;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::seconds(seconds)
}

fn asked() -> AskedChange {
    AskedChange {
        change_event_id: 5,
        settled_at: at(400),
        edits_from: at(68),
        shells_from: at(98),
        changed_at: at(100),
        checkout: "/w/a".to_owned(),
        path: Some("src/a.rs".to_owned()),
        before_sha: Some("bb".to_owned()),
        after_sha: Some("aa".to_owned()),
        decided_at: Some(at(390)),
        offered: Some(json!(["s3", "s7", "unknown"])),
        features: Some(json!({"opt/s3/runs": 0.2, "opt/s7/runs": 0.4, "opt/unknown/none": 1.0})),
        incumbent: Some("s3".to_owned()),
        has_a_write: true,
    }
}

fn wrote(session: i64) -> Wrote {
    Wrote {
        session,
        tool_use_id: 71,
    }
}

#[test]
fn a_late_proof_is_put_beside_the_answer_mike_gave_with_the_numbers_it_had() {
    let Some(found) = example(&asked(), wrote(7)) else {
        panic!("no example");
    };
    assert_eq!(found.item_key, "change:5");
    assert_eq!(
        (found.target.as_str(), found.incumbent.as_deref()),
        ("s7", Some("s3"))
    );
    assert_eq!(Some(found.features), asked().features);
    assert_eq!(Some(found.decided_at), asked().decided_at);
    assert!(found.available_at > found.decided_at);
}

#[test]
fn a_proof_for_a_session_that_was_not_offered_makes_nobody_the_right_answer() {
    let found = example(&asked(), wrote(9));
    let origins = found.as_ref().map(|one| one.ask.clone());
    assert_eq!(found.map(|one| one.target), Some(UNKNOWN.to_owned()));
    let origins = origins.flatten().unwrap_or_default().to_string();
    for named in ["\"3\"", "\"7\"", "\"9\"", "\"71\""] {
        assert!(origins.contains(named), "{named} in {origins}");
    }
}

#[test]
fn a_change_without_a_recorded_question_is_no_example() {
    let never_asked = AskedChange {
        decided_at: None,
        ..asked()
    };
    assert_eq!(example(&never_asked, wrote(7)), None);
    let without_numbers = AskedChange {
        features: None,
        ..asked()
    };
    assert_eq!(example(&without_numbers, wrote(7)), None);
}
