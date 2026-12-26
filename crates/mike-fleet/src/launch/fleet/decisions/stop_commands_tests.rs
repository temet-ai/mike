use super::*;

fn running(ids: &[&str]) -> Vec<BackgroundCommand> {
    ids.iter()
        .map(|id| BackgroundCommand {
            id: (*id).to_owned(),
            command: format!("run {id}"),
        })
        .collect()
}

fn awaited_id(session: Uuid, ids: &[&str], now: DateTime<Utc>) -> Option<String> {
    awaited(session, &running(ids), now).map(|command| command.id.clone())
}

#[test]
fn awaited_a_running_command_is_waited_for_one_hour_from_the_first_stop() {
    let (session, first) = (Uuid::new_v4(), Utc::now());
    let later = |minutes| first + Duration::minutes(minutes);
    assert_eq!(awaited_id(session, &["a"], first).as_deref(), Some("a"));
    assert_eq!(awaited_id(session, &["a"], later(59)).as_deref(), Some("a"));
    assert_eq!(awaited_id(session, &["a"], later(60)), None);
    assert_eq!(
        awaited_id(session, &["a", "b"], later(61)).as_deref(),
        Some("b")
    );
}

#[test]
fn awaited_the_hours_of_two_commands_run_side_by_side() {
    let (session, first) = (Uuid::new_v4(), Utc::now());
    assert!(awaited_id(session, &["a", "b"], first).is_some());
    let after_an_hour = first + Duration::hours(1);
    assert_eq!(awaited_id(session, &["a", "b"], after_an_hour), None);
}

#[test]
fn awaited_nothing_running_is_not_waited_for() {
    assert_eq!(awaited(Uuid::new_v4(), &[], Utc::now()), None);
}
