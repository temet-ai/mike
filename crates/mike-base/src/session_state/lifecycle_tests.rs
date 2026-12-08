use chrono::{Duration, TimeZone, Utc};

use super::*;

fn at(minutes_ago: i64) -> Option<DateTime<Utc>> {
    Some(now() - Duration::minutes(minutes_ago))
}

pub(crate) fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .unwrap_or_else(Utc::now)
}

pub(crate) fn cases() -> Vec<(&'static str, LifecycleFacts, Lifecycle)> {
    vec![
        (
            "recent request reads active",
            LifecycleFacts {
                last_seen: at(2),
                ..Default::default()
            },
            Lifecycle::Active,
        ),
        (
            "heartbeat without request reads open",
            LifecycleFacts {
                last_seen: at(60),
                last_heartbeat_at: at(3),
                ..Default::default()
            },
            Lifecycle::Open,
        ),
        (
            "lease renewal alone reads open",
            LifecycleFacts {
                last_seen: at(60),
                lease_renewed_at: at(4),
                ..Default::default()
            },
            Lifecycle::Open,
        ),
        (
            "quiet session reads idle",
            LifecycleFacts {
                last_seen: at(60),
                last_heartbeat_at: at(40),
                ..Default::default()
            },
            Lifecycle::Idle,
        ),
        (
            "end after activity reads ended",
            LifecycleFacts {
                last_seen: at(30),
                ended_at: at(20),
                ..Default::default()
            },
            Lifecycle::Ended,
        ),
        (
            "request after end reads active",
            LifecycleFacts {
                last_seen: at(1),
                ended_at: at(20),
                ..Default::default()
            },
            Lifecycle::Active,
        ),
        (
            "pre-A release after recent request reads ended",
            LifecycleFacts {
                last_seen: at(3),
                released_at: at(2),
                ..Default::default()
            },
            Lifecycle::Ended,
        ),
        (
            "pre-A re-registration after end reads open",
            LifecycleFacts {
                last_seen: at(30),
                ended_at: at(20),
                lease_renewed_at: at(5),
                ..Default::default()
            },
            Lifecycle::Open,
        ),
        (
            "end with no activity reads ended",
            LifecycleFacts {
                ended_at: at(20),
                ..Default::default()
            },
            Lifecycle::Ended,
        ),
        (
            "end equal to activity reads ended",
            LifecycleFacts {
                last_seen: at(20),
                ended_at: at(20),
                ..Default::default()
            },
            Lifecycle::Ended,
        ),
    ]
}

#[test]
fn lifecycle_of_each_case_reads_expected() {
    for (name, facts, expected) in cases() {
        assert_eq!(Lifecycle::of(&facts, now()), expected, "{name}");
    }
}

#[test]
fn effective_end_after_resume_is_none() {
    let facts = LifecycleFacts {
        last_seen: at(1),
        ended_at: at(10),
        ..Default::default()
    };
    assert_eq!(facts.effective_end(), None);
}

#[test]
fn end_reason_parse_round_trips_every_reason() {
    for reason in EndReason::ALL {
        assert_eq!(EndReason::parse(reason.as_str()), Some(reason));
    }
}
