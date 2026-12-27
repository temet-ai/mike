use chrono::TimeZone;

use super::*;

fn at(day: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 9, minute, 0)
        .single()
        .unwrap_or_default()
}

fn listing() -> Value {
    json!([{ "type": "text", "text": format!(
        "The following skills are {LISTING_MARKER}\n\n- phone: Operate the phone\n- kit:deploy: Deploy the proxy\n\nEnd."
    ) }])
}

fn due(prompt: &str, skill: &str) -> Due {
    Due {
        turn_id: 9,
        session_id: 41,
        family: "session:40".to_owned(),
        asked_at: at(20, 0),
        user_prompt: Some(prompt.to_owned()),
        opened_by: Some("operator".to_owned()),
        skill: skill.to_owned(),
        use_id: "toolu_1".to_owned(),
        loaded_at: at(20, 1),
        applied_at: None,
        project: "/a/project".to_owned(),
        listing: Some(listing()),
    }
}

fn only(rows: Vec<NewExample>) -> anyhow::Result<NewExample> {
    anyhow::ensure!(rows.len() == 1, "expected one example, got {}", rows.len());
    rows.into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("no example"))
}

#[test]
fn a_long_list_gives_one_example_for_each_round_a_live_question_has() {
    let lines: Vec<String> = (0..67)
        .map(|n| format!("- skill-{n:02}: does thing {n}"))
        .collect();
    let text = format!("Skills {LISTING_MARKER}\n\n{}\n\nEnd.", lines.join("\n"));
    let used = Due {
        applied_at: Some(at(20, 5)),
        listing: Some(json!([{ "type": "text", "text": text }])),
        ..due("do thing sixty", "skill-60")
    };
    let rows = examples(&used, &[]);
    let answers: Vec<&str> = rows.iter().map(|row| row.target.as_str()).collect();
    assert_eq!(answers, vec!["none", "skill-60"]);
    for row in &rows {
        let ask = row.ask.clone().unwrap_or_default();
        let offered = ask["questions"]["message_1"]["criteria"].as_object();
        assert!(offered.is_some_and(|offered| offered.contains_key(&row.target)));
        assert!(
            row.features[format!("opt/{}/said", row.target)].is_number() || row.target == "none"
        );
    }
    assert_ne!(rows[0].item_key, rows[1].item_key);
}

#[test]
fn a_skill_the_operator_names_is_his_answer_and_its_name_is_hidden() -> anyhow::Result<()> {
    let row = only(examples(
        &due("use the deploy skill on the proxy", "kit:deploy"),
        &[],
    ))?;
    assert_eq!(
        (row.source.as_str(), row.writer.as_str()),
        ("skill_named", "operator")
    );
    assert_eq!(row.target, "kit:deploy");
    assert_eq!(row.axis, "message_*");
    let again = row.ask.unwrap_or_default();
    assert_eq!(
        again["state"]["messages"][0]["text"],
        "use the   skill on the proxy"
    );
    assert!(again["questions"]["message_1"]["criteria"]["phone"].is_string());
    Ok(())
}

#[test]
fn a_skill_put_to_work_counts_and_one_only_loaded_is_kept_apart() -> anyhow::Result<()> {
    let applied = Due {
        applied_at: Some(at(20, 5)),
        ..due("tap the button on my handset", "phone")
    };
    let row = only(examples(&applied, &[]))?;
    assert_eq!(
        (row.source.as_str(), row.writer.as_str()),
        ("skill_applied", "session")
    );
    assert_eq!(row.available_at, at(20, 5));
    let loaded = due("tap the button on my handset", "phone");
    assert_eq!(source_of(&loaded, "tap the button"), Source::LoadedOnly);
    Ok(())
}

#[test]
fn a_program_that_names_a_skill_is_not_the_operator() {
    let program = Due {
        opened_by: Some("machine".to_owned()),
        ..due("use the phone skill", "phone")
    };
    assert_eq!(
        source_of(&program, "use the phone skill"),
        Source::LoadedOnly
    );
}

#[test]
fn a_word_that_is_also_a_skill_does_not_make_it_the_operators_choice() {
    let word = due("is my phone charged", "phone");
    assert_eq!(source_of(&word, "is my phone charged"), Source::LoadedOnly);
}

#[test]
fn a_skill_asked_for_that_the_session_never_loaded_is_the_operators_answer() -> anyhow::Result<()> {
    let asked = |prompt: &str| Due {
        use_id: String::new(),
        loaded_at: at(20, 0),
        ..due(prompt, "")
    };
    let missed = never_loaded(asked("use the deploy skill on the proxy"));
    let row = only(missed.iter().flat_map(|due| examples(due, &[])).collect())?;
    assert_eq!(
        (row.source.as_str(), row.target.as_str(), row.source_version),
        ("skill_named", "kit:deploy", 2)
    );
    assert_eq!(row.source_key, "turn:9");
    assert_eq!(
        never_loaded(asked("deploy the proxy")).map(|due| due.skill),
        None
    );
    assert_eq!(
        never_loaded(asked("use the gone skill")).map(|due| due.skill),
        None
    );
    Ok(())
}

#[test]
fn a_skill_missing_from_the_list_the_session_saw_gives_no_example() {
    assert!(examples(&due("write it", "unlisted"), &[]).is_empty());
    let unseen = Due {
        listing: None,
        ..due("tap it", "phone")
    };
    assert!(examples(&unseen, &[]).is_empty());
}

#[test]
fn several_skills_in_one_turn_settle_it_only_when_one_was_named() {
    let two = |prompt: &str| vec![due(prompt, "kit:deploy"), due(prompt, "phone")];
    assert!(of_turns(&two("make it ready"), &[]).is_empty());
    let named = of_turns(&two("use the phone skill to make it ready"), &[]);
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].target, "phone");
}

#[test]
fn history_counts_other_sessions_before_the_moment_and_never_later_ones() {
    let load = |session_id, day| Load {
        session_id,
        skill: "phone".to_owned(),
        created_at: at(day, 0),
    };
    let loads = vec![
        load(1, 10),
        load(1, 11),
        load(2, 12),
        load(41, 13),
        load(3, 21),
    ];
    let history = history(&loads, at(20, 0), Some(41));
    assert_eq!(
        history.get("phone"),
        Some(&Loaded {
            sessions: 2,
            in_this_session: true
        })
    );
}
