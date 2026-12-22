use uuid::Uuid;

use super::*;
use crate::session_state::FirstSight;

fn sighting(via: SightedVia, first: FirstSight) -> Sighting {
    Sighting {
        session_uuid: Uuid::new_v4(),
        machine_uuid: Uuid::new_v4(),
        project_id: None,
        cwd: None,
        via,
        admits: false,
        first,
    }
}

fn complete() -> AdmittedFacts {
    AdmittedFacts {
        cwd: None,
        kind_rule: Some("entrypoint_cli".to_owned()),
        launcher_rule: Some("entrypoint_cli".to_owned()),
        seat_role: Some("plain".to_owned()),
        client: Some("claude_code".to_owned()),
        client_version: Some("2.1.1".to_owned()),
        permission_mode: Some("default".to_owned()),
        parent_session_id: Some(1),
    }
}

#[test]
fn plan_complete_row_writes_nothing() {
    let first = FirstSight {
        client: Some("claude_code".to_owned()),
        client_version: Some("2.1.2".to_owned()),
        entrypoint: Some("cli".to_owned()),
        ..FirstSight::default()
    };
    assert_eq!(
        plan(
            false,
            &complete(),
            &sighting(SightedVia::Capture, first),
            None
        ),
        None
    );
}

#[test]
fn plan_runtime_sighting_supersedes_cli_kind() {
    let found = plan(
        false,
        &complete(),
        &sighting(SightedVia::Runtime, FirstSight::default()),
        None,
    );
    assert_eq!(
        found.and_then(|w| w.kind),
        Some((SessionKind::Codex, KindRule::Codex))
    );
}

#[test]
fn plan_created_template_launch_sets_seat_role_and_mode() {
    let launch = LaunchEvidence {
        launched: true,
        run_id: Some("run-1".to_owned()),
        seat: Some("template-db-dev".to_owned()),
        claude_args: Some(serde_json::json!(["--permission-mode", "acceptEdits"])),
        ..LaunchEvidence::default()
    };
    let Some(write) = plan(
        true,
        &AdmittedFacts::default(),
        &sighting(SightedVia::Capture, FirstSight::default()),
        Some(&launch),
    ) else {
        panic!("a created session always writes its first context");
    };
    assert_eq!(
        write.kind,
        Some((SessionKind::Template, KindRule::LaunchSeat))
    );
    assert_eq!(write.seat_role, Some(SeatRole::Template));
    assert_eq!(write.permission_mode.as_deref(), Some("acceptEdits"));
    assert!(write.first_context);
}

#[test]
fn plan_body_read_only_below_entrypoint_evidence() {
    let body =
        br#"{"system":"x-anthropic-billing-header: cc_version=2.1.5; cc_entrypoint=sdk-cli;"}"#;
    let first = FirstSight {
        request_body: Some(bytes::Bytes::from_static(body)),
        ..FirstSight::default()
    };
    let none_rule = AdmittedFacts {
        kind_rule: Some("none".to_owned()),
        ..AdmittedFacts::default()
    };
    let found = plan(
        false,
        &none_rule,
        &sighting(SightedVia::Notebook, first.clone()),
        None,
    );
    assert_eq!(
        found.as_ref().and_then(|w| w.kind),
        Some((SessionKind::Print, KindRule::EntrypointSdk))
    );
    assert_eq!(
        found.and_then(|w| w.client_version).as_deref(),
        Some("2.1.5")
    );
    let cli_rule = AdmittedFacts {
        kind_rule: Some("entrypoint_cli".to_owned()),
        client: Some("claude_code".to_owned()),
        ..AdmittedFacts::default()
    };
    let skipped = plan(
        false,
        &cli_rule,
        &sighting(SightedVia::Capture, first),
        None,
    );
    assert_eq!(skipped.and_then(|w| w.kind), None);
}

#[test]
fn plan_missing_launcher_reads_the_launch_and_keeps_the_kind() {
    let facts = AdmittedFacts {
        launcher_rule: None,
        ..complete()
    };
    assert!(reads_launch(false, &facts));
    assert!(!reads_launch(false, &complete()));
    let launch = LaunchEvidence {
        launched: true,
        launch_id: Some(9),
        run_id: Some("run-1".to_owned()),
        seat: Some("w1".to_owned()),
        ..LaunchEvidence::default()
    };
    let write = plan(
        false,
        &facts,
        &sighting(SightedVia::Capture, FirstSight::default()),
        Some(&launch),
    );
    let launched_for = LaunchedFor {
        run_id: Some("run-1".to_owned()),
        seat: Some("w1".to_owned()),
        ..LaunchedFor::default()
    };
    assert_eq!(
        write,
        Some(FactWrite {
            origin: Some((Launcher::MikeFleet, launched_for, OriginRule::Launch)),
            ..FactWrite::default()
        })
    );
}

#[test]
fn plan_origin_reads_the_first_folder_of_the_session() {
    let facts = AdmittedFacts {
        cwd: Some("/srv/mike".to_owned()),
        ..complete()
    };
    let mut moved = sighting(SightedVia::Capture, FirstSight::default());
    moved.cwd = Some("/srv/mike/.temet/worktrees/a".to_owned());
    assert_eq!(
        plan(false, &facts, &moved, None).and_then(|w| w.origin),
        None
    );
}
