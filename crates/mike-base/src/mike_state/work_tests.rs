use super::super::{Local, MikeState, evaluate};
use super::*;

fn steerer() -> ActorWork {
    ActorWork {
        actor: "fleet_steerer".to_owned(),
        ready: Some(2),
        refused: Some(0),
        waiting: Some(26),
        oldest_ready_secs: Some(2400.0),
        oldest_held_secs: Some(54_000.0),
        calls: 686,
        repeated_calls: 241,
        problems: vec![
            "ready_not_taken".to_owned(),
            "held_too_long".to_owned(),
            "repeats_calls".to_owned(),
        ],
        ..ActorWork::default()
    }
}

#[test]
fn work_problems_are_one_notice_each_and_never_an_alert() {
    let now = Utc::now();
    let healthy = ActorWork {
        actor: "turn_judge".to_owned(),
        ready: Some(1),
        ..ActorWork::default()
    };
    let work = WorkState {
        read_at: Some(now),
        actors: vec![healthy, steerer()],
    };
    let alerts = evaluate(&MikeState::default(), &Local::default(), now).with_work(&work, now);
    assert!(alerts.alerts.iter().all(|fact| fact.id != PROBLEM));
    let notices: Vec<&str> = alerts
        .notices
        .iter()
        .filter(|fact| fact.id == PROBLEM)
        .map(|fact| fact.detail.as_str())
        .collect();
    assert_eq!(
        notices,
        [
            "fleet_steerer: 2 ready and not taken, the oldest for 40 min",
            "fleet_steerer: 0 refused and 26 waiting, the oldest for 15 h",
            "fleet_steerer: 241 of 686 calls in the last day asked the same again",
        ]
    );
}

#[test]
fn work_is_known_for_thirty_minutes() {
    let now = Utc::now();
    let read = |minutes: Option<i64>| WorkState {
        read_at: minutes.map(|minutes| now - TimeDelta::minutes(minutes)),
        actors: vec![steerer()],
    };
    assert!(read(Some(29)).known_at(now).is_some());
    for old in [read(Some(31)), read(None)] {
        assert_eq!(old.known_at(now), None);
        let facts = work_facts(&old, now);
        assert_eq!(facts.len(), 1);
        assert!(!facts[0].known);
        assert!(!facts[0].detail.contains("steerer"), "{}", facts[0].detail);
    }
}
