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
    picked_sessions(room, finds)
}

fn picked_sessions(room: &mut Room, finds: Vec<WorkedFind>) -> Vec<i64> {
    room.pick(finds)
        .iter()
        .map(|find| find.session_id)
        .collect()
}

fn recovery(project_id: i64, session_id: i64) -> WorkedFind {
    WorkedFind {
        project_id,
        ..find(session_id, "recovered_check")
    }
}

#[test]
fn a_busy_project_leaves_room_for_quieter_projects_with_the_same_signal() {
    let mut finds: Vec<_> = (1..=20).map(|session| recovery(1, session)).collect();
    finds.extend([recovery(2, 21), recovery(3, 22)]);
    assert_eq!(
        picked_sessions(&mut Room::for_recent(), finds),
        [1, 21, 22, 2]
    );
}

#[test]
fn the_only_other_route_keeps_a_slot_even_in_a_project_already_picked() {
    let mut finds: Vec<_> = (1..=4).map(|id| recovery(id, id)).collect();
    finds.push(find(5, "other_route"));
    assert_eq!(
        picked_sessions(&mut Room::for_recent(), finds),
        [1, 5, 2, 3]
    );
}

#[test]
fn older_work_remembers_recent_projects_but_starts_a_fresh_mix_of_signals() {
    let mut room = Room::for_recent();
    let recent: Vec<_> = (1..=3).map(|session| recovery(1, session)).collect();
    assert_eq!(picked_sessions(&mut room, recent), [1, 2, 3]);
    let older = vec![find(4, "other_route"), recovery(2, 5)];
    let picked = room
        .left_for_older()
        .map(|mut room| picked_sessions(&mut room, older));
    assert_eq!(picked, Some(vec![5]));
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
