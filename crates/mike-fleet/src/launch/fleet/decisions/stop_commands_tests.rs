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
        is_agent: false,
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

fn agent(id: &str, at: DateTime<Utc>) -> SeatCommand {
    SeatCommand {
        is_agent: true,
        ..launched(id, at)
    }
}

fn listed(id: &str) -> [BackgroundAgent; 1] {
    [BackgroundAgent {
        id: id.to_owned(),
        description: String::new(),
    }]
}

#[test]
fn awaited_agent_an_agent_of_the_seat_is_waited_for_one_hour_from_its_launch() {
    let first = Utc::now();
    let later = |minutes| first + Duration::minutes(minutes);
    let known = [agent("a1", first)];
    let waits = |at| awaited_agent(&listed("a1"), &known, (None, at)).is_some();
    assert!(waits(first) && waits(later(59)));
    assert!(!waits(later(60)));
}

#[test]
fn awaited_agent_needs_claude_code_and_the_capture_to_agree_that_it_runs() {
    let now = Utc::now();
    let waits = |listed: &[BackgroundAgent], known: &[SeatCommand]| {
        awaited_agent(listed, known, (None, now)).is_some()
    };
    let known = [agent("a1", now)];
    assert!(waits(&listed("a1"), &known));
    assert!(!waits(&[], &known), "Claude Code no longer lists it");
    assert!(!waits(&listed("a1"), &[]), "this seat did not start it");
    let ended = [SeatCommand {
        finished_at: Some(now),
        ..agent("a1", now)
    }];
    assert!(!waits(&listed("a1"), &ended));
    assert!(!waits(&listed("a1"), &[launched("a1", now)]), "a command");
}

#[test]
fn awaited_agent_is_known_by_its_description_when_its_id_is_not() {
    let now = Utc::now();
    let known = [agent("a1", now)];
    let by = |description: &str| {
        let listed = [BackgroundAgent {
            id: "other".to_owned(),
            description: description.to_owned(),
        }];
        awaited_agent(&listed, &known, (None, now)).is_some()
    };
    assert!(by("run a1"));
    assert!(!by("run a2") && !by(""));
}

#[test]
fn awaited_agent_one_from_before_the_last_report_belongs_to_earlier_work() {
    let now = Utc::now();
    let reported = now - Duration::minutes(10);
    let waits = |at| {
        let known = [agent("a1", at)];
        awaited_agent(&listed("a1"), &known, (Some(reported), now)).is_some()
    };
    assert!(!waits(reported - Duration::minutes(1)));
    assert!(waits(reported + Duration::minutes(1)));
}

#[test]
fn awaited_an_agent_is_never_taken_for_a_command() {
    let now = Utc::now();
    assert_eq!(awaited_id(&["a"], &[agent("a", now)], now), None);
}

#[test]
fn overdue_an_agent_without_an_end_is_past_its_hour_like_a_command() {
    let first = Utc::now();
    let known = [agent("a1", first)];
    let at = |minutes| overdue(&known, first, first + Duration::minutes(minutes));
    assert_eq!(at(59), None);
    assert_eq!(at(60), Some(Overdue::PastItsHour(&known[0])));
}
