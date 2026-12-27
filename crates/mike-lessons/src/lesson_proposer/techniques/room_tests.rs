use super::*;

fn find(session_id: i64, signal: &str) -> WorkedFind {
    WorkedFind {
        project_id: 1,
        session_id,
        turn_id: session_id,
        request_id: 1,
        signal: signal.to_owned(),
        kind: signal.to_owned(),
        request_ids: vec![1],
    }
}

fn picked(room: &mut Room, finds: &[(i64, &str)]) -> Vec<i64> {
    let finds = finds
        .iter()
        .map(|(session, signal)| find(*session, signal))
        .collect();
    room.pick(finds)
        .iter()
        .map(|find| find.session_id)
        .collect()
}

#[test]
fn pick_takes_one_find_per_session_and_a_mix_of_signals() {
    let mut room = Room {
        slots: 3,
        ..Room::for_recent()
    };
    let finds = [
        (1, "recovered_check"),
        (1, "clean_success"),
        (2, "recovered_check"),
        (3, "recovered_check"),
        (4, "clean_success"),
    ];
    assert_eq!(picked(&mut room, &finds), [1, 4, 2]);
}

#[test]
fn older_work_gets_only_the_slots_and_sessions_that_recent_work_left() {
    let mut room = Room::for_recent();
    let recent = [(1, "recovered_check"), (2, "clean_success")];
    assert_eq!(picked(&mut room, &recent), [1, 2]);
    let left = room.left_for_older();
    assert!(left.is_some(), "two slots are spare");
    let older = [
        (1, "clean_success"),
        (3, "clean_success"),
        (4, "clean_success"),
        (5, "clean_success"),
    ];
    let picked = left.map(|mut room| picked(&mut room, &older));
    assert_eq!(picked, Some(vec![3, 4]));
}

#[test]
fn older_work_gets_nothing_when_recent_work_fills_the_search() {
    let mut room = Room::for_recent();
    let recent: Vec<(i64, &str)> = (1..=5).map(|session| (session, "clean_success")).collect();
    assert_eq!(picked(&mut room, &recent), [1, 2, 3, 4]);
    assert_eq!(room.left_for_older(), None);
}

#[test]
fn older_work_stops_at_a_smaller_share_of_the_daily_calls() {
    let recent = Room::for_recent();
    let recent_share = recent.share_of_daily_calls;
    let older_share = recent
        .left_for_older()
        .map(|room| room.share_of_daily_calls);
    assert!(older_share.is_some_and(|share| share > recent_share));
}
