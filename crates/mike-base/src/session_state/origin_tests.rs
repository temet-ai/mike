use uuid::Uuid;

use super::*;

fn for_issue() -> LaunchedFor {
    LaunchedFor {
        issue: Some("temet-ai/mike#629".to_owned()),
        stage: Some("review".to_owned()),
        role: Some("reviewer".to_owned()),
        ..LaunchedFor::default()
    }
}

fn with_entrypoint(entrypoint: Entrypoint) -> OriginEvidence {
    OriginEvidence {
        entrypoint: Some(entrypoint),
        ..OriginEvidence::default()
    }
}

fn launched(evidence: &OriginEvidence) -> Option<(Launcher, OriginRule)> {
    classify(evidence).map(|(launcher, _, rule)| (launcher, rule))
}

#[test]
fn parse_header_with_the_requests_session_gives_what_for() {
    let session = Uuid::new_v4();
    let value = format!(
        "launcher=temet_work; issue=temet-ai/mike#629; stage=review; role=reviewer; session={session}"
    );
    assert_eq!(
        parse_header(&value, session),
        Some((Launcher::TemetWork, for_issue()))
    );
}

#[test]
fn parse_header_session_differs_is_ignored() {
    let value = format!(
        "launcher=temet_work; stage=review; session={}",
        Uuid::new_v4()
    );
    assert_eq!(parse_header(&value, Uuid::new_v4()), None);
    let ask_kit = format!("launcher=ask_kit; kit=code; session={}", Uuid::new_v4());
    assert_eq!(parse_header(&ask_kit, Uuid::new_v4()), None);
}

#[test]
fn parse_header_without_session_from_ask_kit_is_accepted() {
    let asker = Uuid::new_v4();
    let value = format!("launcher=ask_kit; asker={asker}; kit=code; ask=12");
    let launched_for = LaunchedFor {
        asker: Some(asker),
        kit: Some("code".to_owned()),
        ask: Some("12".to_owned()),
        ..LaunchedFor::default()
    };
    assert_eq!(
        parse_header(&value, Uuid::new_v4()),
        Some((Launcher::AskKit, launched_for))
    );
}

#[test]
fn parse_header_without_session_from_temet_work_is_ignored() {
    assert_eq!(
        parse_header("launcher=temet_work; stage=review", Uuid::new_v4()),
        None
    );
}

#[test]
fn parse_header_unknown_launcher_is_another_program_by_name() {
    let session = Uuid::new_v4();
    let found = parse_header(&format!("launcher=nightly; session={session}"), session);
    let launched_for = LaunchedFor {
        program: Some("nightly".to_owned()),
        ..LaunchedFor::default()
    };
    assert_eq!(found, Some((Launcher::OtherProgram, launched_for)));
    assert_eq!(parse_header(&format!("session={session}"), session), None);
}

#[test]
fn classify_sdk_entrypoint_never_person() {
    let claimed = OriginEvidence {
        header: Some((Launcher::Person, LaunchedFor::default())),
        ..with_entrypoint(Entrypoint::Sdk)
    };
    assert_eq!(
        launched(&claimed),
        Some((Launcher::OtherProgram, OriginRule::Header))
    );
    assert_eq!(
        launched(&with_entrypoint(Entrypoint::Sdk)),
        Some((Launcher::OtherProgram, OriginRule::EntrypointSdk))
    );
    assert_eq!(
        launched(&with_entrypoint(Entrypoint::AskKit)),
        Some((Launcher::AskKit, OriginRule::EntrypointSdk))
    );
    assert_eq!(
        launched(&with_entrypoint(Entrypoint::Cli)),
        Some((Launcher::Person, OriginRule::EntrypointCli))
    );
}

#[test]
fn classify_reads_evidence_in_rank_order() {
    let mut evidence = OriginEvidence {
        header: Some((Launcher::TemetWork, for_issue())),
        launch: Some(LaunchRow {
            launch_id: Some(4),
            run_id: Some("run-1".to_owned()),
            seat: Some("w2".to_owned()),
        }),
        wright: Some(WrightRun {
            run_id: 7,
            mode: "repair".to_owned(),
        }),
        cwd: Some("/home/u/.local/state/ask-kit/warm/cwd".to_owned()),
        first_prompt: Some("Label a new issue of a software project.".to_owned()),
        entrypoint: Some(Entrypoint::Sdk),
    };
    let mut found = Vec::new();
    found.extend(launched(&evidence));
    evidence.header = None;
    found.extend(launched(&evidence));
    evidence.launch = None;
    found.extend(launched(&evidence));
    evidence.wright = None;
    found.extend(launched(&evidence));
    evidence.cwd = Some("/srv/mike/.temet/worktrees/mike-1".to_owned());
    found.extend(launched(&evidence));
    evidence.cwd = Some("/srv/mike".to_owned());
    found.extend(launched(&evidence));
    evidence.first_prompt = None;
    found.extend(launched(&evidence));
    evidence.entrypoint = None;
    assert_eq!(launched(&evidence), None);
    assert_eq!(
        found,
        [
            (Launcher::TemetWork, OriginRule::Header),
            (Launcher::MikeFleet, OriginRule::Launch),
            (Launcher::MikeJob, OriginRule::Wright),
            (Launcher::AskKit, OriginRule::AskKitCwd),
            (Launcher::TemetHerdr, OriginRule::TemetCwd),
            (Launcher::TemetHerdr, OriginRule::Prompt),
            (Launcher::OtherProgram, OriginRule::EntrypointSdk),
        ]
    );
    assert!(
        found
            .windows(2)
            .all(|pair| pair[0].1.supersedes(Some(pair[1].1)))
    );
}

#[test]
fn classify_launch_row_without_run_is_a_spawn() {
    let evidence = OriginEvidence {
        launch: Some(LaunchRow {
            launch_id: Some(41),
            run_id: Some(" ".to_owned()),
            seat: None,
        }),
        ..OriginEvidence::default()
    };
    let launched_for = LaunchedFor {
        launch_id: Some(41),
        ..LaunchedFor::default()
    };
    assert_eq!(
        classify(&evidence),
        Some((Launcher::MikeSpawn, launched_for, OriginRule::Launch))
    );
}

#[test]
fn classify_temet_work_folders_are_temet_work() {
    for cwd in [
        "/home/u/.local/state/temet-work/mike-12",
        "/home/u/.local/state/temet-work-eval/state/readers/mike",
        "/srv/mike/.claude/worktrees/issue-695",
    ] {
        let evidence = OriginEvidence {
            cwd: Some(cwd.to_owned()),
            ..with_entrypoint(Entrypoint::Cli)
        };
        assert_eq!(
            launched(&evidence),
            Some((Launcher::TemetWork, OriginRule::TemetCwd)),
            "{cwd}"
        );
    }
}

#[test]
fn classify_temet_prompts_name_their_purpose() {
    for (prompt, purpose) in [
        ("Label a new issue of a software project.\n…", "label"),
        ("Summarize the work done so far on issue #12 of", "summary"),
    ] {
        let evidence = OriginEvidence {
            first_prompt: Some(prompt.to_owned()),
            ..with_entrypoint(Entrypoint::Sdk)
        };
        let launched_for = LaunchedFor {
            purpose: Some(purpose.to_owned()),
            ..LaunchedFor::default()
        };
        assert_eq!(
            classify(&evidence),
            Some((Launcher::TemetHerdr, launched_for, OriginRule::Prompt))
        );
    }
}

#[test]
fn launched_for_stores_only_the_fields_it_has() {
    assert_eq!(LaunchedFor::default().to_stored(), None);
    let stored = for_issue().to_stored();
    assert_eq!(
        stored,
        Some(serde_json::json!({
            "issue": "temet-ai/mike#629", "stage": "review", "role": "reviewer"
        }))
    );
    assert_eq!(LaunchedFor::of_stored(stored.as_ref()), for_issue());
    assert_eq!(LaunchedFor::of_stored(None), LaunchedFor::default());
}

#[test]
fn entrypoint_of_kind_rule_reads_typed_kinds_as_cli() {
    assert_eq!(
        entrypoint_of_kind_rule(Some(KindRule::EntrypointSdk)),
        Some(Entrypoint::Sdk)
    );
    for rule in [
        KindRule::EntrypointCli,
        KindRule::LaunchPlain,
        KindRule::Flow,
    ] {
        assert_eq!(entrypoint_of_kind_rule(Some(rule)), Some(Entrypoint::Cli));
    }
    assert_eq!(entrypoint_of_kind_rule(Some(KindRule::Probe)), None);
}

#[test]
fn phrase_names_the_work_and_who_asked() {
    assert_eq!(
        for_issue().phrase().as_deref(),
        Some("mike#629 review (reviewer)")
    );
    let seat = LaunchedFor {
        run_id: Some("run-1".to_owned()),
        seat: Some("w2".to_owned()),
        ..LaunchedFor::default()
    };
    assert_eq!(seat.phrase().as_deref(), Some("run run-1 seat w2"));
    let ask = LaunchedFor {
        asker: "683aa521-0000-4000-8000-000000000000".parse().ok(),
        kit: Some("code".to_owned()),
        ..LaunchedFor::default()
    };
    assert_eq!(
        ask.phrase().as_deref(),
        Some("session 683aa521 through code")
    );
    assert_eq!(LaunchedFor::default().phrase(), None);
}
