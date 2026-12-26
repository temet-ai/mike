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

#[test]
fn due_waits_an_hour_after_the_last_search() {
    let first = Instant::now();
    assert!(due(None, first));
    assert!(!due(Some(first), first + SEARCH_EVERY / 2));
    assert!(due(Some(first), first + SEARCH_EVERY));
}

#[test]
fn pick_takes_one_find_per_session_and_a_mix_of_signals() {
    let finds = vec![
        find(1, "recovered_check"),
        find(1, "clean_success"),
        find(2, "recovered_check"),
        find(3, "recovered_check"),
        find(4, "clean_success"),
    ];
    let picked: Vec<i64> = pick(finds, 3).iter().map(|find| find.session_id).collect();
    assert_eq!(picked, [1, 4, 2]);
}
