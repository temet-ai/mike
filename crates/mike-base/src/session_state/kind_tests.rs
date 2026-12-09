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
fn kind_plain_managed_codex_launch_is_codex() {
    let e = KindEvidence {
        launch: Some(LaunchSeat::Plain),
        codex: true,
        ..ev()
    };
    assert_eq!(classify(&e), (SessionKind::Codex, KindRule::Codex));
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
    let legacy = KindEvidence {
        legacy_class: Some("synthetic".into()),
        flow: true,
        ..ev()
    };
    assert_eq!(
        classify(&legacy),
        (SessionKind::Print, KindRule::LegacyClass)
    );
}

#[test]
fn kind_lower_rule_never_overwrites_higher() {
    assert!(!KindRule::Flow.supersedes(Some(KindRule::Lane)));
    assert!(!KindRule::Probe.supersedes(Some(KindRule::ProbeRejected)));
    assert!(KindRule::ProbeRejected.supersedes(Some(KindRule::Probe)));
    assert!(!KindRule::JevProbe.supersedes(Some(KindRule::Probe)));
    assert!(KindRule::LegacyClass.supersedes(Some(KindRule::None)));
    assert!(KindRule::None.supersedes(None));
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
