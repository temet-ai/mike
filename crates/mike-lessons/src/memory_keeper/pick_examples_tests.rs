use chrono::TimeZone;

use super::*;

fn at(minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 9, minute, 0)
        .single()
        .unwrap_or_default()
}

fn past(message: &str) -> Past {
    Past {
        record_id: 5,
        decided_at: at(0),
        state: json!({
            "operator_message": message,
            "recent_turns_newest_first": [],
            "candidate_threads": [
                { "slug": "migration-work", "title": "Move the tables", "goal": "", "days_since_checkpoint": 1.0 },
                { "slug": "ui-polish", "title": "Polish the pages", "goal": "", "days_since_checkpoint": 3.0 },
            ],
        }),
        questions: json!({ QUESTION: { "type": "choice" }, ABOUT: { "type": "noul" } }),
        answers: Some(json!({
            QUESTION: { "type": "choice", "choice": "none", "probabilities": { "none": 0.9 } },
            ABOUT: { "type": "noul", "noul": 0.2 },
        })),
        session_id: 41,
        session_uuid: Uuid::from_u128(4),
        family: "session:40".to_owned(),
        turn_id: 9,
        opened_by: Some("operator".to_owned()),
        ties: Json(BTreeMap::new()),
        threads: vec![Some(21), Some(22)],
        tool: None,
        checkpointed: None,
        used_slug: None,
        known_at: None,
        use_id: None,
        use_row: None,
        earlier_turns: vec![3, 8],
        thread_created_at: None,
        had_its_card: false,
    }
}

fn then_used(message: &str, tool: &str, slug: &str) -> Past {
    Past {
        tool: Some(tool.to_owned()),
        used_slug: Some(slug.to_owned()),
        known_at: Some(at(4)),
        use_id: Some("toolu_1".to_owned()),
        use_row: Some(71),
        thread_created_at: Some(at(0) - Duration::days(6)),
        ..past(message)
    }
}

fn source_and_answer(past: &Past) -> Option<(Source, String)> {
    settled(past).map(|settled| (settled.source, settled.right))
}

#[test]
fn a_thread_the_session_opened_by_itself_is_the_right_one() {
    let used = then_used("go on with it", "work_thread_get", "ui-polish");
    assert_eq!(
        source_and_answer(&used),
        Some((Source::Opened, "ui-polish".to_owned()))
    );
}

#[test]
fn a_thread_opened_after_its_card_was_sent_says_nothing() {
    let used = Past {
        had_its_card: true,
        ..then_used("go on with it", "work_thread_get", "ui-polish")
    };
    assert_eq!(source_and_answer(&used), None);
}

#[test]
fn a_thread_that_was_not_offered_makes_none_of_them_right() {
    let used = then_used("go on with it", "work_thread_get", "deploys");
    assert_eq!(
        source_and_answer(&used),
        Some((Source::OpenedAnother, NONE_KEY.to_owned()))
    );
}

#[test]
fn a_thread_the_message_names_but_that_was_not_offered_is_left_to_the_rule() {
    let named = then_used(
        "add it to the deploy-notes thread",
        "work_thread_get",
        "deploy-notes",
    );
    assert_eq!(source_and_answer(&named), None);
}

fn then_checkpointed(slug: &str, threads: i64) -> Past {
    Past {
        checkpointed: Some(threads),
        ..then_used("go on", "work_thread_checkpoint", slug)
    }
}

#[test]
fn the_only_thread_a_turn_checkpointed_is_the_right_one() {
    assert_eq!(
        source_and_answer(&then_checkpointed("ui-polish", 1)),
        Some((Source::Checkpointed, "ui-polish".to_owned()))
    );
    assert_eq!(
        source_and_answer(&then_checkpointed("deploys", 1)),
        Some((Source::CheckpointedAnother, NONE_KEY.to_owned()))
    );
    assert_eq!(source_and_answer(&then_checkpointed("ui-polish", 2)), None);
}

#[test]
fn a_checkpoint_of_a_thread_whose_card_was_sent_and_an_entry_on_another_say_nothing() {
    let carded = Past {
        had_its_card: true,
        ..then_checkpointed("ui-polish", 1)
    };
    assert_eq!(source_and_answer(&carded), None);
    let entry = then_used("go on", "work_thread_add_entry", "ui-polish");
    assert_eq!(source_and_answer(&entry), None);
}

#[test]
fn the_key_of_an_example_leads_back_to_what_was_asked() {
    for past in [
        past("read ui-polish and check the index"),
        then_checkpointed("ui-polish", 1),
    ] {
        for row in examples(&past) {
            let Some(key) = RecordKey::read(&row.source_key) else {
                panic!("cannot be read: {}", row.source_key);
            };
            assert_eq!((key.record, key.question), (5, row.axis.as_str()));
            let is_masked = key.event.starts_with(NAMED_IN);
            assert_eq!(is_masked, row.source == "thread_named");
        }
    }
}

#[test]
fn a_thread_started_in_the_turn_makes_none_right_and_a_write_to_an_old_one_says_nothing() {
    let started = Past {
        thread_created_at: Some(at(4)),
        ..then_checkpointed("new-idea", 1)
    };
    assert_eq!(
        source_and_answer(&started),
        Some((Source::Started, NONE_KEY.to_owned()))
    );
    let read_only = Past {
        tool: Some("work_thread_get".to_owned()),
        checkpointed: Some(0),
        ..started
    };
    assert_eq!(
        source_and_answer(&read_only),
        None,
        "somebody else started it"
    );
    let wrote = then_used("go on", "work_thread_checkpoint", "ui-polish");
    assert_eq!(source_and_answer(&wrote), None);
}

#[test]
fn silence_and_a_prompt_a_program_wrote_settle_nothing() {
    assert_eq!(source_and_answer(&past("go on with it")), None);
    let program = Past {
        opened_by: Some("machine".to_owned()),
        ..past("read ui-polish first")
    };
    assert_eq!(source_and_answer(&program), None);
}

#[test]
fn a_named_thread_is_hidden_from_the_numbers() {
    let rows = examples(&past("read ui-polish and check the index"));
    let Some(choice) = rows.iter().find(|row| row.axis == QUESTION) else {
        panic!("expected an example of the choice");
    };
    assert_eq!(choice.target, "ui-polish");
    assert_eq!(choice.writer, "operator");
    assert_eq!(choice.incumbent, None);
    assert_eq!(choice.features["opt/ui-polish/said"], json!(0.0));
}

#[test]
fn both_questions_get_the_answer_with_what_mike_said_then() {
    let rows = examples(&then_used("go on", "work_thread_get", "ui-polish"));
    let given: Vec<(&str, &str, Option<&str>)> = rows
        .iter()
        .map(|row| {
            (
                row.axis.as_str(),
                row.target.as_str(),
                row.incumbent.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        given,
        vec![
            (QUESTION, "ui-polish", Some("none")),
            (ABOUT, "true", Some("false"))
        ]
    );
    assert!(rows.iter().all(|row| row.available_at == at(4)));
    assert!(rows.iter().all(|row| row.group_key == "session:40"));
}

#[test]
fn the_same_long_message_in_several_sessions_is_one_group() {
    let long = "Every morning read what the night left behind and put one finding on the thread that covers it";
    let first = then_used(long, "work_thread_get", "ui-polish");
    let second = Past {
        session_uuid: Uuid::from_u128(5),
        family: "session:77".to_owned(),
        ..first.clone()
    };
    let group_of = |past: &Past| examples(past).first().map(|row| row.group_key.clone());
    assert_eq!(group_of(&first), group_of(&second));
    assert_ne!(
        ask_key(first.session_uuid, &first.state),
        ask_key(second.session_uuid, &second.state)
    );
}

#[test]
fn an_example_names_the_turns_the_threads_and_the_call_behind_it_and_holds_no_text() {
    for row in examples(&then_used("go on", "work_thread_get", "ui-polish")) {
        let ask = row.ask.unwrap_or_default();
        let named: Vec<(&str, &str)> = ask["origins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| Some((row["kind"].as_str()?, row["id"].as_str()?)))
            .collect();
        assert_eq!(
            named,
            [
                ("turn", "3"),
                ("turn", "8"),
                ("turn", "9"),
                ("thread", "21"),
                ("thread", "22"),
                ("tool_use", "71")
            ]
        );
        assert_eq!(ask["digest"].as_str().map(str::len), Some(64));
        assert!(!ask.to_string().contains("ui-polish"));
    }
}

#[test]
fn a_choice_with_a_thread_that_cannot_be_named_teaches_only_the_question_about_any() {
    let mut odd = then_used("go on", "work_thread_get", "ui-polish");
    odd.state["candidate_threads"][0]["slug"] = json!("a/b");
    let axes: Vec<String> = examples(&odd).into_iter().map(|row| row.axis).collect();
    assert_eq!(axes, vec![ABOUT.to_owned()]);
}

#[test]
fn a_choice_among_threads_of_which_one_is_gone_teaches_nothing() {
    let mut past = then_used("go on", "work_thread_get", "ui-polish");
    past.threads[1] = None;
    assert!(examples(&past).is_empty());
}
