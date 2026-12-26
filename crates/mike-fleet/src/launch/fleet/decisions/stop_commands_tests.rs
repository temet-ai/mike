use super::*;

fn running(ids: &[&str]) -> Vec<BackgroundCommand> {
    ids.iter()
        .map(|id| BackgroundCommand {
            id: (*id).to_owned(),
            command: format!("run {id}"),
        })
        .collect()
}

fn launched(id: &str, at: DateTime<Utc>) -> SeatCommand {
    SeatCommand {
        task_id: id.to_owned(),
        command: format!("run {id}"),
        launched_at: at,
        finished_at: None,
    }
}

fn ended(id: &str, at: DateTime<Utc>, finished_at: DateTime<Utc>) -> SeatCommand {
    SeatCommand {
        finished_at: Some(finished_at),
        ..launched(id, at)
    }
}

fn awaited_id(ids: &[&str], known: &[SeatCommand], now: DateTime<Utc>) -> Option<String> {
    awaited(&running(ids), known, now).map(|command| command.id.clone())
}

#[test]
fn awaited_a_running_command_is_waited_for_one_hour_from_its_launch() {
    let first = Utc::now();
    let later = |minutes| first + Duration::minutes(minutes);
    let known = [launched("b", later(30)), launched("a", first)];
    assert_eq!(awaited_id(&["a"], &known, first).as_deref(), Some("a"));
    assert_eq!(awaited_id(&["a"], &known, later(59)).as_deref(), Some("a"));
    assert_eq!(awaited_id(&["a"], &known, later(60)), None);
    let second = awaited_id(&["a", "b"], &known, later(61));
    assert_eq!(second.as_deref(), Some("b"));
    assert_eq!(awaited_id(&["a", "b"], &known, later(90)), None);
}

#[test]
fn awaited_a_command_is_known_by_its_line_when_its_id_is_not() {
    let now = Utc::now();
    let known = [SeatCommand {
        task_id: "other".to_owned(),
        ..launched("a", now)
    }];
    assert_eq!(awaited_id(&["a"], &known, now).as_deref(), Some("a"));
}

#[test]
fn awaited_a_command_whose_launch_was_not_captured_is_not_waited_for() {
    assert_eq!(awaited_id(&["a"], &[], Utc::now()), None);
    assert_eq!(awaited_id(&[], &[], Utc::now()), None);
}

#[test]
fn overdue_a_seat_is_woken_once_the_hour_of_its_last_command_is_over() {
    let first = Utc::now();
    let later = |minutes| first + Duration::minutes(minutes);
    let known = [launched("b", later(30)), launched("a", first)];
    assert_eq!(overdue(&known, later(31), later(61)), None);
    assert_eq!(
        overdue(&known, later(31), later(90)),
        Some(Overdue::PastItsHour(&known[0]))
    );
    assert_eq!(
        overdue(&known, later(91), later(200)),
        None,
        "the stop after the hour was judged without the command"
    );
}

#[test]
fn overdue_a_command_that_ended_after_the_last_request_wakes_the_seat() {
    let first = Utc::now();
    let later = |minutes| first + Duration::minutes(minutes);
    let known = [launched("b", later(4)), ended("a", first, later(10))];
    assert_eq!(
        overdue(&known, later(5), later(11)),
        Some(Overdue::Ended(&known[1]))
    );
    assert_eq!(
        overdue(&known, later(10), later(11)),
        None,
        "the seat's last request carried the end"
    );
}

#[test]
fn an_uncaptured_launch_counts_as_running_for_its_first_minute() {
    let (session, first) = (Uuid::new_v4(), Utc::now());
    let commands = running(&["a"]);
    let waited = |now, known: &[SeatCommand]| {
        may_be_captured_yet(session, &commands, known, now).map(|command| command.id.clone())
    };
    assert_eq!(waited(first, &[]).as_deref(), Some("a"));
    let within = first + Duration::seconds(59);
    assert_eq!(waited(within, &[]).as_deref(), Some("a"));
    assert_eq!(waited(within, &[launched("a", first)]), None);
    assert_eq!(waited(first + Duration::seconds(60), &[]), None);
}
