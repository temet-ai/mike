#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests assert on fixtures they built themselves; a broken fixture must fail loudly"
)]
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::report_judge::{ReportToJudge, judge_report};
use super::tests::Canned;
use crate::launch::fleet::check::CheckRequest;
use crate::launch::fleet::check_run::{baseline, requested};
use crate::launch::fleet::commit_tests::scratch_repo;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::events::{
    EventKind, EventPayload, FleetEvent, NewFleetEvent, ReportFiled, SeatLaunchConfirmed,
};
use crate::launch::fleet::floor::Outcome;
use crate::launch::fleet::report::Exercised;
use crate::launch::fleet::status::{FleetHeader, FleetStatus, build_from_record};
use crate::launch::fleet::tests::{complete, parsed};
use crate::launch::fleet::watch::git;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::NewFleet;
use crate::store::persistence::launch::NewRun;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_fleet_running,
};

pub struct Fixture {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub def: FleetDefinition,
    pub seat: Uuid,
    pub run: String,
    pub fleet: Uuid,
    pub sha: String,
    _dir: tempfile::TempDir,
}

pub async fn fixture() -> anyhow::Result<Option<Fixture>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let persist = db.persist().await?;
    let (dir, repo) = scratch_repo().await?;
    let sha = git(&repo, &["rev-parse", "HEAD"], None)
        .await
        .map(|raw| String::from_utf8_lossy(&raw).trim().to_string())
        .ok_or_else(|| anyhow::anyhow!("no head"))?;
    let seat = Uuid::new_v4();
    persist
        .launch()
        .ensure_session_exists(&seat.to_string())
        .await?;
    let mut value = complete();
    value["repo"] = json!(repo);
    let def = parsed(&value);
    let run = format!("fleet-judge-{}", Uuid::new_v4());
    persist
        .launch()
        .upsert_run(&NewRun {
            run_id: run.clone(),
            project_path: Some(repo.clone()),
            backend: "none".into(),
            workspace_ref: None,
            tab_ref: None,
        })
        .await?;
    crate::store::persistence::test_support::seed_fleet_folder(&persist, &repo).await?;
    let fleet = persist
        .fleet()
        .insert_fleet(&NewFleet {
            slug: run.clone(),
            project_path: repo,
            definition: serde_json::to_value(&def)?,
            missing: json!([]),
            created_by: None,
        })
        .await?
        .fleet_uuid;
    seed_fleet_running(&persist, fleet, &run).await?;
    for payload in [
        EventPayload::SeatLaunchConfirmed(SeatLaunchConfirmed { launch_id: 1 }),
        EventPayload::ReportFiled(ReportFiled {
            note_uuid: Uuid::new_v4(),
        }),
    ] {
        persist
            .fleet()
            .append_fleet_event(&NewFleetEvent {
                run_id: run.clone(),
                task: Some("P1".into()),
                session_uuid: Some(seat),
                payload,
            })
            .await?;
    }
    Ok(Some(Fixture {
        db,
        persist,
        def,
        seat,
        run,
        fleet,
        sha,
        _dir: dir,
    }))
}

impl Fixture {
    pub(super) fn report(&self) -> ReportToJudge {
        ReportToJudge {
            run: self.run.clone(),
            fleet: self.fleet.to_string(),
            task: "P1".into(),
            seat: self.seat,
            note: Uuid::new_v4(),
            sha: self.sha.clone(),
            criteria: vec!["C1".into()],
            exercised: Some(Exercised {
                command: "true".into(),
                exit: Some(0),
                output_ref: "receipt 1".into(),
            }),
            tests_changed: vec!["mine/a.txt".into()],
            unestablished: Vec::new(),
        }
    }

    pub(super) fn answer(&self, verdict: &str, needed: Value) -> Value {
        json!({
            "verdict": verdict,
            "criteria": ["C1"],
            "sha": self.sha,
            "evidence_read": ["mine/a.txt"],
            "needed": needed,
            "observation": "the base commit carries mine/a.txt"
        })
    }

    pub async fn receipt(
        &self,
        run: &str,
        (command, commit): (&str, Option<&str>),
        (exit, output): (i32, &str),
    ) -> anyhow::Result<i64> {
        let request: CheckRequest = serde_json::from_value(json!({
            "session": self.seat, "command": command, "commit": commit
        }))?;
        let focus = requested(&self.def, run, &request)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| anyhow::anyhow!("a command has its own receipts"))?;
        let (_, ledger) = baseline::request(&focus.def, &focus.ledger, &request)
            .await
            .map_err(anyhow::Error::msg)?;
        let id = self
            .persist
            .fleet()
            .begin_tree_check(&ledger, &self.sha, command, "rust-P1")
            .await?;
        self.persist
            .fleet()
            .finish_tree_check(id, Some(exit), output, None)
            .await?;
        Ok(id)
    }

    pub(super) async fn verdicts(&self) -> anyhow::Result<Vec<FleetEvent>> {
        Ok(self
            .persist
            .fleet()
            .fleet_events_since(&self.run, 0)
            .await?
            .into_iter()
            .filter(|event| event.kind == EventKind::VerdictRecorded)
            .collect())
    }

    pub(super) async fn inbox(&self) -> anyhow::Result<Vec<String>> {
        Ok(self
            .persist
            .launch()
            .fetch_for_session_with_activity(self.seat)
            .await?
            .inbox
            .into_iter()
            .map(|m| m.row.body)
            .collect())
    }

    async fn status(&self) -> anyhow::Result<FleetStatus> {
        let events = self
            .persist
            .fleet()
            .fleet_events_since(&self.run, 0)
            .await?;
        Ok(build_from_record(
            FleetHeader {
                fleet: self.fleet.to_string(),
                slug: self.run.clone(),
                state: "running".into(),
                run_id: Some(self.run.clone()),
                started_at: Some(Utc::now()),
                finished_at: None,
                now: Utc::now(),
                missing: vec![],
            },
            &self.def,
            &[],
            &[],
            &events,
        ))
    }
}

#[tokio::test]
async fn a_passing_judge_verdict_is_recorded_against_the_report_and_accepts_the_task()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let report = f.report();
    let model = Canned::new(vec![f.answer("pass", Value::Null)]);
    let floor = Outcome::Passed { sha: f.sha.clone() };
    judge_report(&model, &f.persist, &f.def, &report, floor).await?;
    let asked = model.user(0);
    assert!(
        asked.contains("mine/a.txt") && asked.contains("\"task\":\"P1\""),
        "{asked}"
    );
    let verdicts = f.verdicts().await?;
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    assert_eq!(verdicts[0].task.as_deref(), Some("P1"));
    assert_eq!(verdicts[0].session_uuid, None);
    assert_eq!(verdicts[0].payload["criterion"], "C1");
    assert_eq!(verdicts[0].payload["passed"], true);
    assert_eq!(verdicts[0].payload["note_uuid"], json!(report.note));
    let mail = f.inbox().await?;
    assert!(
        !mail.iter().any(|body| body.starts_with("[mike judge]")),
        "a pass is not mailed: {mail:?}"
    );
    let status = f.status().await?;
    let p1 = status.tasks.iter().find(|t| t.id == "P1").unwrap();
    assert_eq!((p1.state.as_str(), p1.passes, p1.fails), ("passed", 1, 0));
    assert!(p1.ready);
    assert_eq!(status.criteria[0].passed, 1);
    assert!(!status.accepted, "C2 has no verdict yet");
    f.db.cleanup().await?;
    Ok(())
}

pub async fn commit_file(repo: &str, path: &str, subject: &str) -> anyhow::Result<String> {
    std::fs::write(
        std::path::Path::new(repo).join(path),
        format!("{subject}\n"),
    )?;
    let run = async |args: &[&str]| {
        git(repo, args, None)
            .await
            .ok_or_else(|| anyhow::anyhow!("git {args:?} failed"))
    };
    run(&["add", path]).await?;
    run(&["commit", "-q", "-m", subject]).await?;
    let head = run(&["rev-parse", "HEAD"]).await?;
    Ok(String::from_utf8_lossy(&head).trim().to_string())
}

#[tokio::test]
async fn the_judge_is_given_every_commit_of_the_task_and_none_of_a_peers() -> anyhow::Result<()> {
    let Some(mut f) = fixture().await? else {
        return Ok(());
    };
    let repo = f.def.repo.clone();
    let first = commit_file(&repo, "mine/first.txt", "first of P1").await?;
    let peers = commit_file(&repo, "theirs/peer.txt", "work of P2").await?;
    let second = commit_file(&repo, "mine/second.txt", "second of P1").await?;
    for (task, sha) in [("P1", &first), ("P2", &peers), ("P1", &second)] {
        let landed = crate::launch::fleet::events::CommitLanded {
            sha: sha.clone(),
            ..Default::default()
        };
        crate::launch::fleet::commit_landed::record(&f.persist, &f.run, (task, f.seat), landed)
            .await
            .map_err(anyhow::Error::msg)?;
    }
    f.sha = second;
    let model = Canned::new(vec![f.answer("pass", Value::Null)]);
    let floor = Outcome::Passed { sha: f.sha.clone() };
    judge_report(&model, &f.persist, &f.def, &f.report(), floor).await?;
    let asked = model.user(0);
    let at = |text: &str| asked.find(text);
    assert!(
        at("first of P1").is_some() && at("first of P1") < at("second of P1"),
        "{asked}"
    );
    assert_eq!(at("work of P2"), None, "{asked}");
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn the_judge_is_given_the_cited_receipts_of_commands_and_none_of_another_run()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let long = format!("{}\n12 tests run: 12 passed", "Compiling\n".repeat(900));
    let shared = f
        .receipt(&f.run, ("cargo test -p one", None), (0, &long))
        .await?;
    let at_commit = f
        .receipt(
            &f.run,
            ("cargo test -p two", Some(&f.sha)),
            (100, "1 failed"),
        )
        .await?;
    let foreign = f
        .receipt(
            &format!("{}-again", f.run),
            ("cargo test -p three", None),
            (0, "not this run"),
        )
        .await?;
    let mut report = f.report();
    report.exercised = Some(Exercised {
        command: "cargo test -p one".into(),
        exit: Some(0),
        output_ref: format!("receipt {shared}"),
    });
    report.unestablished = vec![format!("see receipt {at_commit} and receipt {foreign}")];
    let model = Canned::new(vec![f.answer("pass", Value::Null)]);
    let floor = Outcome::Passed { sha: f.sha.clone() };
    judge_report(&model, &f.persist, &f.def, &report, floor).await?;
    let asked: Value = serde_json::from_str(&model.user(0))?;
    let cited = asked["report"]["cited_receipts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(cited.len(), 2, "{cited:?}");
    assert_eq!(cited[0]["receipt"], shared);
    assert_eq!(cited[0]["command"], "cargo test -p one");
    assert_eq!(cited[0]["exit_code"], 0);
    let tail = cited[0]["output_tail"].as_str().unwrap_or_default();
    assert!(tail.ends_with("12 tests run: 12 passed"), "{tail}");
    assert_eq!(tail.chars().count(), 2_000);
    assert_eq!(
        cited[1],
        json!({
            "receipt": at_commit, "command": "cargo test -p two",
            "exit_code": 100, "output_tail": "1 failed"
        })
    );
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_failing_judge_verdict_sends_the_task_to_rework_with_what_is_needed() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let model = Canned::new(vec![f.answer("fail", json!("a test for the empty string"))]);
    let floor = Outcome::Passed { sha: f.sha.clone() };
    judge_report(&model, &f.persist, &f.def, &f.report(), floor).await?;
    let verdicts = f.verdicts().await?;
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    assert_eq!(verdicts[0].payload["passed"], false);
    assert_eq!(verdicts[0].payload["needed"], "a test for the empty string");
    let mail = f.inbox().await?;
    assert!(
        mail.iter().any(|body| {
            body.starts_with("[mike judge] FAIL task P1 C1")
                && body.contains("Needed before a pass: a test for the empty string")
        }),
        "{mail:?}"
    );
    let status = f.status().await?;
    let p1 = status.tasks.iter().find(|t| t.id == "P1").unwrap();
    assert_eq!((p1.state.as_str(), p1.passes, p1.fails), ("rework", 0, 1));
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_judge_that_cannot_answer_records_no_verdict_and_returns_the_error() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let model = Canned::new(Vec::new());
    let floor = Outcome::Passed { sha: f.sha.clone() };
    assert!(
        judge_report(&model, &f.persist, &f.def, &f.report(), floor)
            .await
            .is_err()
    );
    assert!(f.verdicts().await?.is_empty());
    assert!(
        f.inbox().await?.is_empty(),
        "the pass retries; the seat hears of a verdict or a give-up"
    );
    let status = f.status().await?;
    let p1 = status.tasks.iter().find(|t| t.id == "P1").unwrap();
    assert_eq!(p1.state, "awaiting acceptance");
    f.db.cleanup().await?;
    Ok(())
}
