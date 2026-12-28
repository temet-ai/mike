use std::sync::Mutex;
use std::time::Duration;

use uuid::Uuid;

use super::sight::{Closer, KillOrder, Sight, Watch, close_silent};
use super::supervise_tests::{at, kinds, woken_in_vain};
use super::{Action, SeatFacts, decide_seat};

struct Fake {
    is_busy: bool,
    sight: Sight,
    closes: bool,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn seeing(sight: Sight) -> Self {
        Self {
            is_busy: false,
            sight,
            closes: true,
            calls: Mutex::default(),
        }
    }

    fn called(&self, what: &str) {
        let mut calls = self.calls.lock().unwrap_or_else(|held| held.into_inner());
        calls.push(what.to_owned());
    }

    fn calls(&self) -> Vec<String> {
        let calls = self.calls.lock().unwrap_or_else(|held| held.into_inner());
        calls.clone()
    }
}

#[async_trait::async_trait]
impl Closer for Fake {
    async fn has_open_request(&self, _: Uuid) -> bool {
        self.is_busy
    }

    async fn sight(&self, _: Uuid) -> Result<Sight, String> {
        Ok(self.sight)
    }

    async fn close_and_see(&self, _: Uuid) -> Result<(), String> {
        self.called("close");
        self.closes.then_some(()).ok_or_else(|| "open".to_owned())
    }

    async fn count_failed(&self, key: &str) {
        self.called(key);
    }
}

fn order() -> anyhow::Result<KillOrder> {
    let steps = decide_seat(&woken_in_vain(), at(420));
    match steps.into_iter().next() {
        Some(Action::KillSeat {
            must_end: Some(order),
            ..
        }) => Ok(order),
        other => anyhow::bail!("the seat is not closed: {other:?}"),
    }
}

#[tokio::test]
async fn a_seat_is_closed_only_when_nothing_changed_since_the_decision() -> anyhow::Result<()> {
    let order = order()?;
    let session = woken_in_vain().session;

    let same = Fake::seeing(order.sight);
    assert_eq!(close_silent(&same, session, &order).await, Ok(()));
    assert_eq!(same.calls(), ["close"]);

    let mut newer = order.sight;
    newer.last_seen = Some(at(419));
    let mut in_a_call = order.sight;
    in_a_call.step = in_a_call.step.map(|mut step| {
        step.open_call_at = Some(at(419));
        step
    });
    for changed in [newer, in_a_call, Sight::default()] {
        let went_on = Fake::seeing(changed);
        assert!(close_silent(&went_on, session, &order).await.is_err());
        assert!(went_on.calls().is_empty(), "{:?}", went_on.calls());
    }

    let mut busy = Fake::seeing(order.sight);
    busy.is_busy = true;
    assert!(close_silent(&busy, session, &order).await.is_err());
    assert!(busy.calls().is_empty(), "{:?}", busy.calls());
    Ok(())
}

#[tokio::test]
async fn a_seat_that_does_not_close_is_counted() -> anyhow::Result<()> {
    let order = order()?;
    let mut stuck = Fake::seeing(order.sight);
    stuck.closes = false;
    let closed = close_silent(&stuck, woken_in_vain().session, &order).await;
    assert!(closed.is_err());
    assert_eq!(stuck.calls(), ["close".to_owned(), order.failed]);
    Ok(())
}

fn watched_from(seconds: i64) -> SeatFacts {
    let mut seat = woken_in_vain();
    seat.silence.watched_since = Some(at(seconds));
    seat
}

#[test]
fn a_seat_last_seen_before_mike_started_is_shown_and_not_replaced() {
    let restarted = watched_from(310);
    assert!(decide_seat(&restarted, at(729)).is_empty());
    assert_eq!(kinds(&decide_seat(&restarted, at(730))), ["needs_you"]);
    let watched = watched_from(-600);
    assert_eq!(
        kinds(&decide_seat(&watched, at(420))),
        ["kill_seat", "replace"]
    );
}

#[test]
fn a_call_without_a_result_is_shown_after_two_hours_and_never_closed() {
    let mut in_a_call = woken_in_vain();
    in_a_call.silence.step = in_a_call.silence.step.map(|mut step| {
        step.open_call_at = Some(at(0));
        step
    });
    assert!(decide_seat(&in_a_call, at(7199)).is_empty());
    assert_eq!(kinds(&decide_seat(&in_a_call, at(7200))), ["needs_you"]);
    in_a_call.woken_at = None;
    assert_eq!(kinds(&decide_seat(&in_a_call, at(7200))), ["needs_you"]);
    in_a_call.silence.is_waiting = true;
    assert!(decide_seat(&in_a_call, at(90_000)).is_empty());
}

#[test]
fn a_pass_after_a_sleep_starts_the_watch_again() {
    let up = Duration::from_secs;
    let mut watch = Watch::begin(at(1000), up(600));
    assert_eq!(watch.since(), at(400));
    assert!(!watch.look(at(1020), up(620)));
    assert!(!watch.look(at(1200), up(800)), "a slow pass is no sleep");
    assert_eq!(watch.since(), at(400));
    assert!(watch.look(at(5000), up(820)), "asleep for an hour");
    assert_eq!(watch.since(), at(5000));
    assert!(!watch.look(at(5020), up(840)));
    assert!(watch.look(at(5400), up(1220)), "no pass for five minutes");
    assert_eq!(watch.since(), at(5400));
}
