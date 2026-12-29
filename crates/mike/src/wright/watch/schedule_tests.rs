use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::sync::watch::Sender;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::notices::{Noticed, Notices};
use super::wakes::{CHANGE_DELAY, Wakes, Woken, scopes};
use super::{Pass, Schedule, TICK, TOGGLE_POLL, WORKER, watch};
use crate::change_feed::ChangeFeed;
use crate::feature_toggles::FeatureToggles;
use crate::mike_state::signals::Topic;
use crate::mike_state::{InForce, MikeState};
use crate::settings::SettingsOverlay;
use crate::store::models::RowChangedTable;
use crate::store::persistence::state::mike_now::{MikeNowRow, WorkerRoleRow};
use crate::store::persistence::wright::CheckRow;
use crate::worker_state::WorkerRecord;

const A: Uuid = Uuid::from_u128(0xa);
const B: Uuid = Uuid::from_u128(0xb);
const SECOND: Duration = Duration::from_secs(1);

fn role(name: &str, holder: Uuid) -> WorkerRoleRow {
    WorkerRoleRow {
        role: name.to_owned(),
        holder_machine: Some(holder),
        status: "running".to_owned(),
        ..WorkerRoleRow::default()
    }
}

fn state() -> MikeState {
    MikeState {
        read_at: Some(DateTime::UNIX_EPOCH),
        machine: Some(A),
        machines: vec![MikeNowRow::for_tests(A), MikeNowRow::for_tests(B)],
        roles: vec![
            role("wright_watch", A),
            role("rerank_nightly", B),
            role("embedder", B),
        ],
        failing: crate::mike_state::cache::FailingNow::default(),
    }
}

fn down(machine: usize) -> MikeState {
    let mut state = state();
    state.machines[machine].up = false;
    state
}

fn link_failed(mut state: MikeState, machine: usize) -> MikeState {
    state.machines[machine].links = json!([{"link": "provider:codex", "condition": "logged_out"}]);
    state
}

fn check(name: &str, cadence: &str, params: Value) -> CheckRow {
    CheckRow {
        name: name.to_owned(),
        source: "workers".to_owned(),
        cadence: cadence.to_owned(),
        expects: "healthy".to_owned(),
        probe: "sql".to_owned(),
        query: Some("SELECT 1".to_owned()),
        params,
        enabled: true,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

fn lease() -> CheckRow {
    check(
        "lease",
        "event",
        json!({"wakes": ["role", "machine"], "subject": "role"}),
    )
}

fn setting() -> CheckRow {
    check(
        "setting",
        "regular",
        json!({"wakes": ["role", "link", "machine", "settings"], "subject": "machine"}),
    )
}

fn noted(states: &[(u64, MikeState)], start: Instant) -> Wakes {
    let mut wakes = Wakes::default();
    wakes.pass_over(&state());
    for (secs, state) in states {
        wakes.note_state(state, start + Duration::from_secs(*secs));
    }
    wakes
}

fn subjects(check: &CheckRow, woken: &Woken) -> anyhow::Result<Vec<Option<String>>> {
    Ok(scopes(check, woken)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .map(|scope| scope.subject)
        .collect())
}

fn due(wakes: &mut Wakes, at: Instant) -> anyhow::Result<Woken> {
    wakes
        .take_due(at)
        .ok_or_else(|| anyhow::anyhow!("nothing was due"))
}

#[test]
fn a_change_gone_within_sixty_seconds_wakes_nothing() {
    let start = Instant::now();
    let mut wakes = noted(&[(0, down(1)), (59, state())], start);
    assert_eq!(wakes.next_due(), None);
    assert_eq!(wakes.take_due(start + TICK), None);
    let mut held = noted(&[(0, down(1))], start);
    assert_eq!(held.take_due(start + 59 * SECOND), None);
    assert!(held.take_due(start + 60 * SECOND).is_some());
    assert_eq!(held.take_due(start + TICK), None);
}

#[test]
fn a_second_change_waits_its_own_sixty_seconds() -> anyhow::Result<()> {
    let start = Instant::now();
    let both = link_failed(down(1), 0);
    let mut wakes = noted(&[(0, down(1)), (50, both)], start);
    let first = due(&mut wakes, start + 60 * SECOND)?;
    assert_eq!(first.signals.len(), 1);
    assert_eq!(first.signals[0].0.topic, Topic::Machine);
    wakes.note_state(&down(1), start + 70 * SECOND);
    assert_eq!(wakes.take_due(start + TICK), None);
    Ok(())
}

#[test]
fn a_machine_change_gives_only_that_machine_and_the_roles_it_held() -> anyhow::Result<()> {
    let start = Instant::now();
    let mut gone = down(1);
    gone.roles[2].holder_machine = Some(A);
    let mut wakes = noted(&[(0, gone)], start);
    let woken = due(&mut wakes, start + 60 * SECOND)?;
    assert_eq!(
        subjects(&lease(), &woken)?,
        [
            Some("embedder".to_owned()),
            Some("rerank_nightly".to_owned())
        ]
    );
    let mut alone = noted(&[(0, down(1))], start);
    let woken = due(&mut alone, start + 60 * SECOND)?;
    assert_eq!(subjects(&setting(), &woken)?, [Some(B.to_string())]);
    Ok(())
}

#[test]
fn a_link_change_wakes_the_checks_on_links_for_its_machine_alone() -> anyhow::Result<()> {
    let start = Instant::now();
    let mut wakes = noted(&[(0, link_failed(state(), 0))], start);
    let woken = due(&mut wakes, start + 60 * SECOND)?;
    assert_eq!(subjects(&setting(), &woken)?, [Some(A.to_string())]);
    assert_eq!(subjects(&lease(), &woken)?, []);
    let fleet = check("fleet", "regular", json!({"wakes": ["link", "dependency"]}));
    let whole = scopes(&fleet, &woken).map_err(anyhow::Error::msg)?;
    assert_eq!(whole.len(), 1);
    assert_eq!(whole[0].subject, None);
    assert_eq!(whole[0].woken_by, ["link"]);
    assert!(whole[0].woken_at.is_some());
    let untouched = check("queries", "regular", json!({}));
    assert_eq!(subjects(&untouched, &woken)?, []);
    Ok(())
}

#[test]
fn a_settings_change_runs_the_whole_check_once() -> anyhow::Result<()> {
    let start = Instant::now();
    let mut changed = down(1);
    for machine in &mut changed.machines {
        machine.settings_version = Some(8);
    }
    let mut wakes = noted(&[(0, changed)], start);
    let woken = due(&mut wakes, start + 60 * SECOND)?;
    assert_eq!(subjects(&setting(), &woken)?, [None]);
    Ok(())
}

#[test]
fn a_request_error_waits_thirty_seconds_and_wakes_an_event_check_without_a_list()
-> anyhow::Result<()> {
    let start = Instant::now();
    let mut wakes = noted(&[], start);
    wakes.note_error(start);
    wakes.note_error(start + 10 * SECOND);
    assert_eq!(wakes.take_due(start + 29 * SECOND), None);
    let woken = due(&mut wakes, start + 30 * SECOND)?;
    assert_eq!(wakes.next_due(), None);
    let plain = check("failures", "event", json!({"window_minutes": 60}));
    assert_eq!(subjects(&plain, &woken)?, [None]);
    assert_eq!(subjects(&lease(), &woken)?, []);
    Ok(())
}

#[test]
fn a_wakes_list_that_names_an_unknown_change_is_refused() {
    let odd = check("odd", "regular", json!({"wakes": ["weather"]}));
    let refused = scopes(&odd, &Woken::default()).err();
    assert!(refused.is_some_and(|reason| reason.contains("weather")));
}

fn toggles(wright: bool) -> InForce {
    InForce::new(
        FeatureToggles {
            wright,
            ..FeatureToggles::default()
        },
        SettingsOverlay::default(),
    )
}

struct Watched {
    states: Sender<Arc<MikeState>>,
    feed: ChangeFeed,
    passes: RefCell<Vec<(Duration, Pass)>>,
    skips: RefCell<(Option<String>, i32)>,
}

impl Watched {
    fn new() -> Self {
        Self {
            states: tokio::sync::watch::channel(Arc::new(state())).0,
            feed: ChangeFeed::new(),
            passes: RefCell::default(),
            skips: RefCell::default(),
        }
    }

    async fn run(&self, wright: bool, holds_role: bool, traffic: impl Future<Output = ()>) {
        let mut notices = Notices::new(self.states.subscribe(), self.feed.clone());
        let record = WorkerRecord::detached(WORKER);
        let shutdown = CancellationToken::new();
        let toggles = toggles(wright);
        let start = Instant::now();
        let traffic = async {
            traffic.await;
            shutdown.cancel();
        };
        tokio::join!(
            traffic,
            watch(&mut notices, &toggles, &record, &shutdown, |kind| {
                self.passes.borrow_mut().push((start.elapsed(), kind));
                async move { holds_role }
            })
        );
        *self.skips.borrow_mut() = (record.last_skip(), record.counts_for_tests().skips);
    }

    fn woken(&self) -> Vec<(u64, Vec<Topic>)> {
        self.passes
            .borrow()
            .iter()
            .filter_map(|(at, kind)| match kind {
                Pass::Woken(woken) => Some((
                    at.as_secs(),
                    woken.signals.iter().map(|(s, _)| s.topic).collect(),
                )),
                Pass::Regular => None,
            })
            .collect()
    }

    fn regular(&self) -> Vec<u64> {
        self.passes
            .borrow()
            .iter()
            .filter(|(_, kind)| *kind == Pass::Regular)
            .map(|(at, _)| at.as_secs())
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn the_watch_runs_a_change_after_a_minute_and_an_error_after_half_of_one() {
    let watched = Watched::new();
    let traffic = async {
        tokio::time::sleep(10 * SECOND).await;
        watched.feed.record(RowChangedTable::RequestErrors, None);
        watched
            .states
            .send_replace(Arc::new(link_failed(state(), 0)));
        tokio::time::sleep(80 * SECOND).await;
    };
    watched.run(true, true, traffic).await;
    assert_eq!(watched.regular(), [0]);
    assert_eq!(
        watched.woken(),
        [(40, vec![Topic::RequestError]), (70, vec![Topic::Link]),]
    );
}

#[tokio::test(start_paused = true)]
async fn changes_on_a_machine_without_the_role_are_not_kept() {
    let watched = Watched::new();
    let traffic = async {
        tokio::time::sleep(10 * SECOND).await;
        watched.feed.record(RowChangedTable::RequestErrors, None);
        watched.states.send_replace(Arc::new(down(1)));
        tokio::time::sleep(TICK).await;
    };
    watched.run(true, false, traffic).await;
    assert_eq!(watched.woken(), []);
    assert_eq!(watched.regular().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_switched_off_watch_keeps_no_change_and_is_recorded_while_notices_arrive() {
    let watched = Watched::new();
    let traffic = async {
        for n in 0..58 {
            let next = if n % 2 == 0 { down(1) } else { state() };
            watched.states.send_replace(Arc::new(next));
            watched.feed.record(RowChangedTable::RequestErrors, None);
            tokio::time::sleep(SECOND).await;
        }
    };
    watched.run(false, true, traffic).await;
    assert!(watched.passes.borrow().is_empty());
    assert_eq!(*watched.skips.borrow(), (Some("toggle_off".to_owned()), 4));
}

#[tokio::test(start_paused = true)]
async fn a_closed_state_channel_leaves_the_five_minute_pass() {
    let mut watched = Watched::new();
    let states = std::mem::replace(
        &mut watched.states,
        tokio::sync::watch::channel(Arc::new(state())).0,
    );
    let mut notices = Notices::new(states.subscribe(), watched.feed.clone());
    drop(states);
    let toggles = toggles(true);
    let record = WorkerRecord::detached(WORKER);
    let shutdown = CancellationToken::new();
    let passes = std::cell::Cell::new(0);
    tokio::join!(
        async {
            tokio::time::sleep(2 * TICK + SECOND).await;
            shutdown.cancel();
        },
        watch(&mut notices, &toggles, &record, &shutdown, |_| {
            passes.set(passes.get() + 1);
            async { true }
        })
    );
    assert_eq!(passes.get(), 3);
}

#[tokio::test]
async fn switching_on_makes_a_regular_pass_due_at_once_and_drops_what_was_seen() {
    let mut schedule = Schedule::new(true, &state());
    schedule.holds_role = true;
    schedule.next_regular = Instant::now() + TICK;
    schedule.note(Noticed::RequestError, &state());
    schedule.note(Noticed::State, &down(1));
    assert!(schedule.wakes.next_due().is_some());

    schedule.switch(false, &down(1));
    assert_eq!(schedule.wakes.next_due(), None);
    assert!(schedule.wake() <= Instant::now() + TOGGLE_POLL);
    schedule.switch(true, &down(1));
    assert_eq!(schedule.due(Instant::now()), Some(Pass::Regular));
    assert_eq!(schedule.due(Instant::now()), None);
    let after_both_delays = Instant::now() + CHANGE_DELAY + SECOND;
    assert_eq!(schedule.due(after_both_delays), None);
    assert!(schedule.wake() <= Instant::now() + TOGGLE_POLL);
}
