use chrono::DateTime;

use super::*;
use crate::llm::decisions::registry::RETIRED;
use crate::llm::decisions::view::{EffectCount, Gap};

const POINT: &str = "mail_reply_link";

fn noon() -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::days(20_000)
}

fn asked(point: &str, model: &str) -> Newest {
    Newest {
        point: point.to_owned(),
        asked_at: noon() - Duration::hours(2),
        question_set: format!("{point}_v1"),
        model: model.to_owned(),
        model_requested: model.to_owned(),
        applied_at: Some(noon() - Duration::hours(3)),
    }
}

fn due(kind: &str, reason: Option<&str>, times: i64) -> Due {
    Due {
        point: POINT.to_owned(),
        kind: kind.to_owned(),
        reason: reason.map(str::to_owned),
        times,
    }
}

fn share(kind: &str, right: i64, total: i64) -> KindShare {
    KindShare {
        point: POINT.to_owned(),
        kind: kind.to_owned(),
        total,
        right,
    }
}

fn shown(toggles: &FeatureToggles, settings: &SettingsOverlay, read: &Read) -> PointsReport {
    let conditions = Conditions {
        toggles,
        settings,
        fitted_models: true,
        lesson_model_here: None,
        now: noon(),
        days: 7,
    };
    report(&conditions, read)
}

fn on() -> FeatureToggles {
    FeatureToggles {
        decisions: true,
        judge_worker: true,
        session_judge: false,
        ..FeatureToggles::default()
    }
}

fn find<'a>(report: &'a PointsReport, point: &str) -> anyhow::Result<&'a PointSummary> {
    let found = report.points.iter().find(|p| p.def.point == point);
    found.ok_or_else(|| anyhow::anyhow!("{point} is not in the report"))
}

#[test]
fn the_report_lists_every_registered_point_and_no_retired_name() {
    let read = Read {
        newest: vec![asked("text_origin", "typesafe/jev-1.14")],
        ..Read::default()
    };
    let report = shown(&on(), &SettingsOverlay::default(), &read);
    assert_eq!(report.points.len(), POINTS.len());
    assert!(
        report
            .points
            .iter()
            .all(|p| !RETIRED.contains(&p.def.point))
    );
    let s = &report.states;
    assert_eq!(s.learned + s.rule + s.inactive + s.unresolved, POINTS.len());
}

#[test]
fn skips_failures_and_lost_rows_are_counted_apart_from_what_was_asked() -> anyhow::Result<()> {
    let read = Read {
        newest: vec![asked(POINT, "local/small-1")],
        volume: vec![Volume {
            point: POINT.to_owned(),
            asked: 10,
            answered: 7,
            applied: 5,
            timeouts: 2,
            errors: 1,
            ..Volume::default()
        }],
        traced: Traced {
            due: vec![
                due("eligible", None, 12),
                due("settled_by_rule", Some("explicit_reference"), 3),
                due("no_candidates", Some("no_earlier_mail"), 4),
                due("passed_over", Some("no_earlier_mail"), 6),
            ],
            attempts: vec![Attempted {
                point: POINT.to_owned(),
                reused: 2,
                breaker_open: 1,
                ..Attempted::default()
            }],
            effects: vec![EffectCount {
                point: POINT.to_owned(),
                consumer: "mail".to_owned(),
                action: "linked".to_owned(),
                recorded: 5,
                delivered: 4,
                not_delivered: 1,
                overridden: 0,
                last_at: noon(),
            }],
            gaps: vec![Gap {
                point: POINT.to_owned(),
                lost: 9,
            }],
        },
        ..Read::default()
    };
    let report = shown(&on(), &SettingsOverlay::default(), &read);
    let mail = find(&report, POINT)?;
    assert_eq!(mail.volume.eligible, Some(25));
    assert_eq!((mail.volume.by_rule, mail.volume.reused), (3, 2));
    assert_eq!(mail.volume.lost, 9);
    let skipped: Vec<(&str, i64)> = mail
        .volume
        .bypassed
        .iter()
        .map(|b| (b.reason.as_str(), b.count))
        .collect();
    assert_eq!(
        skipped,
        vec![
            ("no earlier mail", 10),
            ("the model was paused after repeated failures", 1)
        ]
    );
    assert_eq!((mail.effects.delivered, mail.effects.failed), (4, 1));
    let answers = mail.answered_by.as_ref();
    assert_eq!(
        answers.map(|a| (a.kind, a.name.as_str())),
        Some(("model", "small-1"))
    );
    assert_eq!(find(&report, "turn_judge")?.volume.eligible, None);
    Ok(())
}

#[test]
fn a_rule_is_told_from_the_last_28_days_whatever_window_is_shown() -> anyhow::Result<()> {
    let read = Read {
        newest: vec![asked(POINT, "local/small-1")],
        traced: Traced {
            due: vec![due("eligible", None, 5)],
            ..Traced::default()
        },
        due_lately: vec![
            due("eligible", None, 20),
            due("settled_by_rule", Some("explicit_reference"), 90),
        ],
        ..Read::default()
    };
    let report = shown(&on(), &SettingsOverlay::default(), &read);
    let mail = find(&report, POINT)?;
    assert_eq!(mail.state, State::Rule);
    assert_eq!(mail.volume.by_rule, 0);
    assert!(
        mail.why
            .starts_with("A rule in code settled 90 of 110 cases")
    );
    Ok(())
}

#[test]
fn a_fleet_that_sets_a_point_apart_is_named_beside_the_mode() -> anyhow::Result<()> {
    let read = Read {
        fleets: vec![FleetMode {
            point: "fleet_wake_check".to_owned(),
            fleet: "a-fleet".to_owned(),
            worker: Some("docs".to_owned()),
            mode: "off".to_owned(),
        }],
        ..Read::default()
    };
    let report = shown(&on(), &SettingsOverlay::default(), &read);
    let wake = find(&report, "fleet_wake_check")?;
    assert_eq!(wake.policy.exceptions.len(), 1);
    assert!(find(&report, "fleet_triage")?.policy.exceptions.is_empty());
    Ok(())
}

#[test]
fn clues_and_agreement_never_add_to_proof() -> anyhow::Result<()> {
    let read = Read {
        newest: vec![asked(POINT, "local/small-1")],
        labels: vec![
            share("partial", 90, 93),
            share("claude", 8, 9),
            share("jev", 5, 6),
            share("own_model", 4, 4),
        ],
        ..Read::default()
    };
    let report = shown(&on(), &SettingsOverlay::default(), &read);
    let mail = find(&report, POINT)?;
    assert_eq!(mail.labels.independent, Share::default());
    assert_eq!(
        mail.labels.partial,
        Share {
            right: 90,
            total: 93
        }
    );
    assert_eq!(mail.labels.own_model, 4);
    assert_eq!(mail.state, State::Unresolved);
    assert!(mail.why.starts_with("No proven case yet."));
    Ok(())
}

#[test]
fn a_point_is_off_with_its_mode_its_only_caller_or_the_layer() -> anyhow::Result<()> {
    let mut settings = SettingsOverlay::default();
    settings
        .decisions_point_modes
        .insert("skill_trigger".to_owned(), "off".to_owned());
    let read = Read::default();
    let report = shown(&on(), &settings, &read);
    let skill = find(&report, "skill_trigger")?;
    assert_eq!(
        (skill.policy.mode.as_str(), skill.policy.in_force),
        ("off", false)
    );
    let session = find(&report, "session_judge")?;
    assert_eq!(session.policy.mode, "on");
    assert_eq!(
        session.why,
        "The session judge is off, and nothing else asks this point."
    );
    assert_eq!(find(&report, "fleet_triage")?.policy.source, "fleet");
    let all_off = FeatureToggles {
        decisions: false,
        ..on()
    };
    let report = shown(&all_off, &settings, &read);
    assert!(!report.layer.on);
    assert_eq!(report.states.inactive, POINTS.len());
    Ok(())
}
