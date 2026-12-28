use std::collections::{HashSet, VecDeque};

use chrono::{Duration, Utc};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::{
    AuditLaunch, Effects, IDLE_MINUTES, Ledger, OneShot, close_idle, is_idle, start_after_close,
    told_key, worth_watching,
};
use crate::launch::KillReport;

const HERE: Uuid = Uuid::from_u128(0xA);
const ELSEWHERE: Uuid = Uuid::from_u128(0xB);
const PID: i32 = 4242;

#[derive(Default)]
struct Fake {
    launched: Mutex<Vec<AuditLaunch>>,
    killed: Mutex<Vec<Uuid>>,
    closed: Mutex<Vec<i64>>,
    told: Mutex<HashSet<String>>,
    fail_launch: bool,
    kill_answers: Mutex<VecDeque<Result<KillReport, String>>>,
    pid_present: Option<bool>,
}

fn answer(surface: Option<&str>, closed: bool, process_exited: Option<bool>) -> KillReport {
    KillReport {
        session: Uuid::from_u128(1),
        surface: surface.map(str::to_string),
        closed,
        process_exited,
        note: None,
    }
}

fn ended() -> KillReport {
    answer(Some("pane"), true, Some(true))
}

#[async_trait::async_trait]
impl Effects for Fake {
    async fn launch(&self, launch: &AuditLaunch) -> Result<(), String> {
        if self.fail_launch {
            return Err("backend down".to_string());
        }
        self.launched.lock().await.push(launch.clone());
        Ok(())
    }

    async fn kill(&self, session: Uuid) -> Result<KillReport, String> {
        self.killed.lock().await.push(session);
        let next = self.kill_answers.lock().await.pop_front();
        next.unwrap_or_else(|| Ok(ended()))
    }

    fn process_present(&self, _pid: i32) -> Option<bool> {
        self.pid_present
    }

    async fn record_closed(&self, launch_id: i64, _reason: &str) -> Result<(), String> {
        self.closed.lock().await.push(launch_id);
        Ok(())
    }
}

#[async_trait::async_trait]
impl Ledger for Fake {
    async fn already(&self, key: &str) -> bool {
        self.told.lock().await.contains(key)
    }

    async fn mark(&self, key: &str) {
        self.told.lock().await.insert(key.to_string());
    }
}

fn shot(id: i64, status: Option<&str>, quiet_minutes: i64, brief: bool) -> OneShot {
    OneShot {
        launch_id: id,
        session: Uuid::from_u128(id as u128),
        folder: "/repo".to_string(),
        opened: true,
        pid: Some(PID),
        machine: Some(HERE),
        has_brief: brief,
        last_status: status.map(str::to_string),
        last_seen: Some(Utc::now() - Duration::minutes(quiet_minutes)),
    }
}

#[tokio::test]
async fn a_closed_run_requests_one_rule_audit_launch_carrying_its_run_id() -> anyhow::Result<()> {
    let fake = Fake::default();
    let run = "fleet-fleet-open-three-a0670582";
    assert!(start_after_close(&fake, &fake, "/repo", run).await);
    assert!(
        !start_after_close(&fake, &fake, "/repo", run).await,
        "a second close tick must not start a second audit"
    );
    let launched = fake.launched.lock().await;
    let [launch] = launched.as_slice() else {
        anyhow::bail!("expected one launch, got {}", launched.len());
    };
    assert_eq!(launch.source_run, run);
    assert!(launch.run_id.ends_with(run));
    assert!(launch.prompt.contains(run));
    assert_eq!(launch.folder, "/repo");
    assert!(fake.told.lock().await.contains(&told_key(run)));
    Ok(())
}

#[tokio::test]
async fn a_failed_audit_launch_is_not_recorded_so_the_next_tick_retries() -> anyhow::Result<()> {
    let fake = Fake {
        fail_launch: true,
        ..Fake::default()
    };
    assert!(!start_after_close(&fake, &fake, "/repo", "fleet-x").await);
    assert!(fake.told.lock().await.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_one_shot_that_finished_its_first_turn_and_sat_idle_is_closed_and_recorded()
-> anyhow::Result<()> {
    let fake = Fake::default();
    let shots = vec![
        shot(1, Some("Complete"), IDLE_MINUTES + 1, true),
        shot(2, Some("Complete"), 1, true),
        shot(3, Some("Streaming"), IDLE_MINUTES + 30, true),
        shot(4, Some("Complete"), IDLE_MINUTES + 30, false),
        shot(5, None, IDLE_MINUTES + 30, true),
    ];
    let closed = close_idle(&fake, &shots, Some(HERE), Utc::now(), &mut HashSet::new()).await;
    assert_eq!(closed, vec![1]);
    assert_eq!(*fake.killed.lock().await, vec![Uuid::from_u128(1)]);
    assert_eq!(*fake.closed.lock().await, vec![1]);
    assert!(is_idle(&shots[0], Utc::now()));
    assert!(!is_idle(&shots[1], Utc::now()));
    Ok(())
}

fn finished(id: i64) -> OneShot {
    shot(id, Some("Complete"), IDLE_MINUTES + 1, true)
}

#[tokio::test]
async fn an_auditor_whose_process_was_not_seen_to_end_stays_open_and_is_tried_again()
-> anyhow::Result<()> {
    let unresolved = [
        Ok(answer(None, false, None)),
        Ok(answer(Some("pane"), false, None)),
        Ok(answer(Some("pane"), true, Some(false))),
        Ok(answer(Some("pane"), true, None)),
        Err("terminal backend down".to_string()),
    ];
    for unresolved in unresolved {
        let case = format!("{unresolved:?}");
        let fake = Fake {
            kill_answers: Mutex::new(VecDeque::from([unresolved, Ok(ended())])),
            pid_present: Some(true),
            ..Fake::default()
        };
        let shots = [finished(1)];
        let mut reported = HashSet::new();

        let first = close_idle(&fake, &shots, Some(HERE), Utc::now(), &mut reported).await;
        assert!(first.is_empty(), "{case}");
        assert!(fake.closed.lock().await.is_empty(), "{case}");
        assert_eq!(reported, HashSet::from([1]), "{case}");

        let second = close_idle(&fake, &shots, Some(HERE), Utc::now(), &mut reported).await;
        assert_eq!(second, vec![1], "{case}");
        assert_eq!(fake.killed.lock().await.len(), 2, "{case}");
        assert_eq!(*fake.closed.lock().await, vec![1], "{case}");
        assert!(reported.is_empty(), "{case}");
    }
    Ok(())
}

#[tokio::test]
async fn an_auditor_of_another_or_unknown_machine_is_neither_killed_nor_recorded()
-> anyhow::Result<()> {
    let fake = Fake {
        pid_present: Some(false),
        ..Fake::default()
    };
    let mut elsewhere = finished(1);
    elsewhere.machine = Some(ELSEWHERE);
    let mut unknown = finished(2);
    unknown.machine = None;
    let mut reported = HashSet::new();
    let shots = [elsewhere, unknown];
    let closed = close_idle(&fake, &shots, Some(HERE), Utc::now(), &mut reported).await;
    assert!(closed.is_empty());
    assert!(fake.killed.lock().await.is_empty());
    assert!(fake.closed.lock().await.is_empty());
    assert!(reported.is_empty());
    Ok(())
}

#[tokio::test]
async fn an_auditor_whose_pane_and_process_are_already_gone_is_recorded() -> anyhow::Result<()> {
    let fake = Fake {
        kill_answers: Mutex::new(VecDeque::from([Ok(answer(None, false, None))])),
        pid_present: Some(false),
        ..Fake::default()
    };
    let mut reported = HashSet::new();
    let closed = close_idle(&fake, &[finished(1)], Some(HERE), Utc::now(), &mut reported).await;
    assert_eq!(closed, vec![1]);
    assert_eq!(*fake.closed.lock().await, vec![1]);
    Ok(())
}

#[tokio::test]
async fn a_missing_recorded_pid_proves_nothing_while_a_surface_hosts_the_session()
-> anyhow::Result<()> {
    let fake = Fake {
        kill_answers: Mutex::new(VecDeque::from([Ok(answer(Some("other"), false, None))])),
        pid_present: Some(false),
        ..Fake::default()
    };
    let mut reported = HashSet::new();
    let shots = [finished(1)];
    let closed = close_idle(&fake, &shots, Some(HERE), Utc::now(), &mut reported).await;
    assert!(closed.is_empty());
    assert!(fake.closed.lock().await.is_empty());
    Ok(())
}

#[test]
fn only_an_audit_that_may_be_this_machines_keeps_the_loop_ticking() {
    let mut elsewhere = finished(1);
    elsewhere.machine = Some(ELSEWHERE);
    let mut unknown = finished(2);
    unknown.machine = None;
    assert!(!worth_watching(&[], Some(HERE), |_| true));
    assert!(!worth_watching(
        std::slice::from_ref(&elsewhere),
        Some(HERE),
        |_| true
    ));
    assert!(worth_watching(
        &[elsewhere, finished(3)],
        Some(HERE),
        |_| false
    ));
    assert!(worth_watching(
        std::slice::from_ref(&unknown),
        Some(HERE),
        |_| true
    ));
    assert!(!worth_watching(&[unknown], Some(HERE), |_| false));
}
