use super::*;

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn mail(id: u128, minutes: i64) -> Sent {
    Sent {
        id: Uuid::from_u128(id),
        queued_at: at(minutes),
        body: String::new(),
    }
}

fn reply(id: Option<u128>, minutes: i64) -> Reply<'static> {
    Reply {
        id: id.map(Uuid::from_u128),
        body: "done",
        written_at: at(minutes),
    }
}

fn seen(candidates: &[Candidate]) -> Vec<(u128, bool)> {
    candidates
        .iter()
        .map(|c| (c.id.as_u128(), c.came_after_last_sent))
        .collect()
}

#[test]
fn a_message_that_came_after_the_reply_is_not_one_it_can_answer() {
    let between = Mail {
        received: vec![mail(1, 2_000), mail(2, 2_010), mail(3, 2_031)],
        sent: vec![mail(9, 2_005), mail(10, 2_030)],
    };
    let found = between.answerable(&reply(Some(10), 2_030), None);
    assert_eq!(seen(&found), [(1, false), (2, true)]);
}

#[test]
fn only_the_newest_eight_of_a_day_are_offered() {
    let between = Mail {
        received: (0..12).map(|n| mail(n, 2_000 + n as i64)).collect(),
        sent: Vec::new(),
    };
    let found = between.answerable(&reply(None, 3_446), None);
    let ids: Vec<u128> = found.iter().map(|c| c.id.as_u128()).collect();
    assert_eq!(ids, [6, 7, 8, 9, 10, 11]);
    let found = between.answerable(&reply(None, 2_500), None);
    assert_eq!(found.len(), MOST);
}

#[test]
fn a_client_may_narrow_the_messages_but_not_add_one_that_is_not_there() {
    let between = Mail {
        received: vec![mail(1, 2_000), mail(2, 2_001)],
        sent: Vec::new(),
    };
    let only = [Uuid::from_u128(1), Uuid::from_u128(77)];
    let found = between.answerable(&reply(None, 2_010), Some(&only));
    assert_eq!(seen(&found), [(1, true)]);
}
