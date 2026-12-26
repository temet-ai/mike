use super::*;

fn ev() -> KindEvidence {
    KindEvidence::default()
}

#[test]
fn kind_launch_seat_beats_entrypoint() {
    let e = KindEvidence {
        launch: Some(LaunchSeat::FleetSeat),
        entrypoint: Some(Entrypoint::Sdk),
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::FleetSeat, KindRule::LaunchSeat));
}

#[test]
fn kind_launch_seat_uses_seat_fact_prefix() {
    assert_eq!(
        LaunchSeat::of(None, Some("template-a")),
        LaunchSeat::Template
    );
    assert_eq!(LaunchSeat::of(None, Some("templater")), LaunchSeat::Plain);
    assert_eq!(LaunchSeat::of(Some(" "), Some("worker")), LaunchSeat::Plain);
    assert_eq!(
        LaunchSeat::of(Some("run-1"), Some("coordinator")),
        LaunchSeat::Plain
    );
    assert_eq!(
        LaunchSeat::of(Some("run-1"), Some("worker-2")),
        LaunchSeat::FleetSeat
    );
}

#[test]
fn kind_template_seat_sets_role() {
    assert_eq!(
        SeatRole::of(Some("template-x"), Some(4)),
        SeatRole::Template
    );
    assert_eq!(SeatRole::of(Some("worker"), Some(4)), SeatRole::Fork);
    assert_eq!(SeatRole::of(Some("worker"), None), SeatRole::Plain);
}

#[test]
fn kind_codex_session_is_named_by_who_uses_it() {
    let codex = || KindEvidence {
        codex: true,
        ..ev()
    };
    assert_eq!(classify(&codex()), (SessionKind::Codex, KindRule::Codex));
    let launched = KindEvidence {
        launch: Some(LaunchSeat::Plain),
        ..codex()
    };
    assert_eq!(
        classify(&launched),
        (SessionKind::Interactive, KindRule::LaunchPlain)
    );
    let in_a_stage_folder = KindEvidence {
        cwd: Some("/work/app/.temet/worktrees/issue-7".into()),
        ..codex()
    };
    assert_eq!(
        classify(&in_a_stage_folder),
        (SessionKind::Stage, KindRule::StageCwd)
    );
    for (entrypoint, named) in [
        (
            Entrypoint::Cli,
            (SessionKind::Interactive, KindRule::EntrypointCli),
        ),
        (
            Entrypoint::Sdk,
            (SessionKind::Print, KindRule::EntrypointSdk),
        ),
    ] {
        let seen = KindEvidence {
            entrypoint: Some(entrypoint),
            ..codex()
        };
        assert_eq!(classify(&seen), named);
        assert!(named.1.supersedes(Some(KindRule::Codex)));
    }
}

#[test]
fn kind_launched_sdk_session_is_print() {
    let e = KindEvidence {
        launch: Some(LaunchSeat::Plain),
        entrypoint: Some(Entrypoint::Sdk),
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::Print, KindRule::EntrypointSdk));
}

#[test]
fn kind_wright_investigation_is_wright_engineer() {
    let e = KindEvidence {
        wright: true,
        entrypoint: Some(Entrypoint::Sdk),
        ..ev()
    };
    assert_eq!(
        classify(&e),
        (SessionKind::WrightEngineer, KindRule::Wright)
    );
}

#[test]
fn kind_ask_kit_cwd_beats_sdk_entrypoint() {
    let e = KindEvidence {
        cwd: Some("/home/unit/.local/state/ask-kit/warm/cwd".into()),
        entrypoint: Some(Entrypoint::Sdk),
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::AskKit, KindRule::AskKitCwd));
}

#[test]
fn kind_ask_kit_entrypoint_is_ask_kit() {
    let e = KindEvidence {
        cwd: Some("/tmp".into()),
        entrypoint: Entrypoint::of("ask-kit-images"),
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::AskKit, KindRule::EntrypointSdk));
}

#[test]
fn kind_sdk_entrypoint_is_print() {
    let e = KindEvidence {
        entrypoint: Entrypoint::of("sdk-cli"),
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::Print, KindRule::EntrypointSdk));
}

#[test]
fn kind_path_beats_probe() {
    let e = KindEvidence {
        cwd: Some("/tmp/x".into()),
        probe: Some(ProbeEvidence::Matched {
            verdict: Some(false),
        }),
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::Print, KindRule::Path));
}

#[test]
fn kind_probe_rejected_falls_back_to_lower_evidence() {
    let e = KindEvidence {
        probe: Some(ProbeEvidence::Matched {
            verdict: Some(false),
        }),
        entrypoint: Some(Entrypoint::Cli),
        ..ev()
    };
    assert_eq!(
        classify(&e),
        (SessionKind::Interactive, KindRule::ProbeRejected)
    );
    let pending = KindEvidence {
        probe: Some(ProbeEvidence::Matched { verdict: None }),
        ..e.clone()
    };
    assert_eq!(classify(&pending), (SessionKind::Print, KindRule::Probe));
}

#[test]
fn kind_lane_and_fallbacks_rank_in_order() {
    let lane = KindEvidence {
        lane: Some(SessionKind::Workflow),
        entrypoint: Some(Entrypoint::Cli),
        ..ev()
    };
    assert_eq!(classify(&lane), (SessionKind::Workflow, KindRule::Lane));
    let flow = KindEvidence { flow: true, ..ev() };
    assert_eq!(classify(&flow), (SessionKind::Interactive, KindRule::Flow));
    assert_eq!(classify(&ev()), (SessionKind::Unknown, KindRule::None));
}

#[test]
fn kind_lower_rule_never_overwrites_higher() {
    assert!(!KindRule::Flow.supersedes(Some(KindRule::Lane)));
    assert!(!KindRule::Probe.supersedes(Some(KindRule::ProbeRejected)));
    assert!(KindRule::ProbeRejected.supersedes(Some(KindRule::Probe)));
    assert!(KindRule::ProbeRejected.supersedes(Some(KindRule::JevProbe)));
    assert!(!KindRule::JevProbe.supersedes(Some(KindRule::ProbeRejected)));
    assert!(!KindRule::JevProbe.supersedes(Some(KindRule::Probe)));
    assert!(KindRule::LegacyClass.supersedes(Some(KindRule::None)));
    assert!(KindRule::None.supersedes(None));
}

#[test]
fn kind_stage_folders_are_stage() {
    for cwd in [
        "/mnt/data/projects/temet/temet-proxy/.temet/worktrees/mike-604",
        "/Users/d/projects/temet/temet-herdr/.temet/worktrees/x/crates",
        "/home/unit/.local/state/temet-work-eval/state/worktrees/mike/1",
        "/home/unit/.local/state/temet-work/state/readers",
        "/home/unit/.local/state/temet-work-eval/state/readers/mike",
        "/mnt/data/projects/temet/temet-proxy/.claude/worktrees/issue-604",
        "/mnt/data/projects/temet/temet-work/.claude/worktrees/readers",
        "/mnt/data/projects/temet/temet-work/.claude/worktrees/issue-12/src/",
    ] {
        let e = KindEvidence {
            cwd: Some(cwd.into()),
            entrypoint: Some(Entrypoint::Cli),
            ..ev()
        };
        assert_eq!(
            classify(&e),
            (SessionKind::Stage, KindRule::StageCwd),
            "{cwd}"
        );
    }
}

#[test]
fn kind_other_folders_are_not_stage() {
    for cwd in [
        "/mnt/data/projects/x",
        "/mnt/data/projects/temet/temet-proxy/.claude/worktrees/wright-fixes",
        "/mnt/data/projects/temet/temet-proxy/.claude/worktrees/issue-notes",
        "/mnt/data/projects/temet/temet-proxy/.claude/worktrees/readers-old",
        "/home/unit/.local/state/other/state/worktrees/x",
        "/mnt/data/projects/temet/temet-proxy/state/worktrees/x",
    ] {
        let e = KindEvidence {
            cwd: Some(cwd.into()),
            entrypoint: Some(Entrypoint::Cli),
            ..ev()
        };
        assert_eq!(
            classify(&e),
            (SessionKind::Interactive, KindRule::EntrypointCli),
            "{cwd}"
        );
    }
}

#[test]
fn kind_stage_cwd_ranks_below_seats_and_ask_kit() {
    let seat = KindEvidence {
        launch: Some(LaunchSeat::FleetSeat),
        cwd: Some("/srv/temet-proxy/.temet/worktrees/a".into()),
        ..ev()
    };
    assert_eq!(
        classify(&seat),
        (SessionKind::FleetSeat, KindRule::LaunchSeat)
    );
    let ask_kit = KindEvidence {
        cwd: Some("/home/unit/.local/state/ask-kit/warm/cwd".into()),
        ..ev()
    };
    assert_eq!(
        classify(&ask_kit),
        (SessionKind::AskKit, KindRule::AskKitCwd)
    );
    assert!(KindRule::StageCwd.supersedes(Some(KindRule::LegacyClass)));
    assert!(KindRule::StageCwd.supersedes(Some(KindRule::EntrypointCli)));
    assert!(!KindRule::StageCwd.supersedes(Some(KindRule::LaunchSeat)));
    assert_eq!(SessionKind::Stage.class_code(), "operator");
}

#[test]
fn kind_and_rule_names_round_trip() {
    for kind in SessionKind::ALL {
        assert_eq!(SessionKind::parse(kind.as_str()), Some(kind));
    }
    for rule in KindRule::ALL {
        assert_eq!(KindRule::parse(rule.as_str()), Some(rule));
    }
}

#[test]
fn a_folder_claude_code_makes_for_itself_is_scratch_and_a_persons_folder_is_not() {
    for scratch in [
        "/tmp/claude-1000/s/1/scratchpad",
        "/private/tmp/claude-501/s/601217774006/scratchpad/try",
        "/home/unit/.claude/.cache/tmp/claude-1000/-mnt-data/x",
    ] {
        assert!(is_claude_scratch(scratch), "{scratch}");
    }
    for own in [
        "/home/dawiddutoit",
        "/tmp/claude-notes/x",
        "/tmp/tw-trust-probe-79",
        "/mnt/data/projects/temet/temet-proxy",
        "/home/unit/projects/claude-1000/x",
    ] {
        assert!(!is_claude_scratch(own), "{own}");
    }
}
