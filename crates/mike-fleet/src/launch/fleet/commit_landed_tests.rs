use std::os::unix::fs::PermissionsExt as _;
use std::time::Instant;

use super::*;
use crate::launch::fleet::commit::{CommitReport, CommitRequest, commit};
use crate::launch::fleet::commit_tests::{scratch_def, scratch_repo, scratch_seated};
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::events::{EventKind, FleetEvent};
use crate::launch::fleet::watch::git;
use crate::store::persistence::launch::NewRun;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

pub const RUN: &str = "fleet-landed";
pub const SEAT: &str = "db-dev-M";
const MESSAGE: &str = "feat: my slice\n\nIt says what changed and why.";
const WAITS_WITHIN: Duration = Duration::from_secs(4);
const WAITERS: &str = "SELECT count(*) FROM pg_locks
  WHERE NOT granted
    AND relation = 'launch.fleet_events'::regclass
    AND database = (SELECT oid FROM pg_database WHERE datname = current_database())";

pub struct Fixture {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub dir: tempfile::TempDir,
    pub repo: String,
    pub def: FleetDefinition,
    pub session: Uuid,
}

pub async fn fixture() -> anyhow::Result<Option<Fixture>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let persist = db.persist().await?;
    let (dir, repo) = scratch_repo().await?;
    let run = NewRun {
        run_id: RUN.to_owned(),
        project_path: Some(repo.clone()),
        backend: "herdr".to_owned(),
        workspace_ref: None,
        tab_ref: None,
    };
    persist.launch().upsert_run(&run).await?;
    Ok(Some(Fixture {
        db,
        persist,
        dir,
        def: scratch_def(&repo),
        repo,
        session: Uuid::from_u128(61),
    }))
}

impl Fixture {
    pub async fn commit(&self, run: &str) -> anyhow::Result<CommitReport> {
        std::fs::write(self.dir.path().join("mine/a.txt"), "two\n")?;
        let request = CommitRequest {
            session: self.session,
            message: MESSAGE.into(),
            paths: vec![],
            allow_empty: false,
        };
        let verifier = Verifier {
            persist: Some(&self.persist),
            run,
        };
        let seated = scratch_seated(self.session);
        Ok(commit(&self.def, &seated, &request, verifier).await)
    }

    pub async fn said(&self, args: &[&str]) -> anyhow::Result<String> {
        let raw = git(&self.repo, args, None)
            .await
            .ok_or_else(|| anyhow::anyhow!("git {args:?}"))?;
        Ok(String::from_utf8(raw)?.trim().to_string())
    }

    pub async fn hide_the_record(&self) -> anyhow::Result<()> {
        self.rename("fleet_events", "fleet_events_away").await
    }

    pub async fn show_the_record(&self) -> anyhow::Result<()> {
        self.rename("fleet_events_away", "fleet_events").await
    }

    async fn rename(&self, from: &'static str, to: &'static str) -> anyhow::Result<()> {
        let rename = format!("ALTER TABLE launch.{from} RENAME TO {to}");
        sqlx::query(sqlx::AssertSqlSafe(rename))
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    async fn landed(&self) -> anyhow::Result<Vec<FleetEvent>> {
        let mut events = self.persist.fleet().fleet_events_since(RUN, 0).await?;
        events.retain(|event| event.kind == EventKind::CommitLanded);
        Ok(events)
    }

    async fn a_record_waits(&self) -> anyhow::Result<()> {
        let began = Instant::now();
        while began.elapsed() < WAITS_WITHIN {
            let waiting: i64 = sqlx::query_scalar(WAITERS)
                .fetch_one(self.persist.pool())
                .await?;
            if waiting > 0 {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        anyhow::bail!("no record of a commit was written within {WAITS_WITHIN:?}")
    }
}

fn assert_says_only_what_the_seat_wrote(message: &str, session: Uuid) {
    assert_eq!(message, MESSAGE);
    for internal in [SEAT, &session.to_string(), "Fleet-"] {
        assert!(!message.contains(internal), "{internal} in {message}");
    }
}

async fn assert_recorded(f: &Fixture, sha: String, verified: String) -> anyhow::Result<()> {
    let landed = f.landed().await?;
    assert_eq!(landed.len(), 1, "{landed:?}");
    let event = &landed[0];
    assert_eq!(event.run_id, RUN);
    assert_eq!(event.task.as_deref(), Some("M"));
    assert_eq!(event.session_uuid, Some(f.session));
    let expected = CommitLanded {
        sha,
        seat: Some(SEAT.into()),
        verified: Some(verified),
    };
    assert_eq!(event.decode()?, EventPayload::CommitLanded(expected));
    Ok(())
}

#[tokio::test]
async fn a_fleet_commit_says_what_the_seat_wrote_and_the_database_says_who_made_it()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let report = f.commit(RUN).await?;
    assert_eq!(report.refused, None, "{report:?}");
    let message = f.said(&["log", "-1", "--format=%B"]).await?;
    assert_says_only_what_the_seat_wrote(&message, f.session);
    let sha = f.said(&["rev-parse", "HEAD"]).await?;
    assert_recorded(&f, sha, report.verified).await?;
    f.db.cleanup().await
}

type Held = sqlx::Transaction<'static, sqlx::Postgres>;

async fn hold_the_record(f: &Fixture) -> anyhow::Result<Held> {
    let mut held = f.persist.pool().begin().await?;
    sqlx::query("LOCK TABLE launch.fleet_events IN EXCLUSIVE MODE")
        .execute(&mut *held)
        .await?;
    Ok(held)
}

async fn tip_while_the_record_waits(f: &Fixture, held: Held) -> anyhow::Result<String> {
    f.a_record_waits().await?;
    let tip = f.said(&["rev-parse", "main"]).await?;
    held.rollback().await?;
    Ok(tip)
}

#[tokio::test]
async fn the_branch_does_not_move_until_the_record_is_written() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let before = f.said(&["rev-parse", "main"]).await?;
    let held = hold_the_record(&f).await?;
    let (report, tip) = tokio::join!(f.commit(RUN), tip_while_the_record_waits(&f, held));
    assert_eq!(tip?, before, "the commit is not in the branch yet");
    let sha = f.said(&["rev-parse", "main"]).await?;
    assert_eq!(report?.sha, Some(sha));
    assert_eq!(f.landed().await?.len(), 1);
    f.db.cleanup().await
}

fn move_the_branch_before_the_commit(f: &Fixture) -> anyhow::Result<()> {
    let hooks = f.dir.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks)?;
    let hook = hooks.join("pre-commit");
    std::fs::write(
        &hook,
        "#!/bin/sh\ngit update-ref refs/heads/main \"$(git commit-tree 'HEAD^{tree}' -p HEAD -m other)\"\n",
    )?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[tokio::test]
async fn a_commit_that_loses_the_branch_to_another_leaves_no_landed_event() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    move_the_branch_before_the_commit(&f)?;
    let report = f.commit(RUN).await?;
    assert_eq!(report.sha, None, "{report:?}");
    assert!(
        report
            .refused
            .as_deref()
            .is_some_and(|why| why.contains("the branch moved")),
        "{report:?}"
    );
    assert_eq!(f.said(&["log", "-1", "--format=%s"]).await?, "other");
    assert!(f.landed().await?.is_empty());
    f.db.cleanup().await
}

#[tokio::test]
async fn a_record_that_cannot_be_written_leaves_the_commit_and_a_warning() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let report = f.commit("a-run-the-database-does-not-know").await?;
    assert_eq!(report.refused, None, "{report:?}");
    let sha = f.said(&["rev-parse", "main"]).await?;
    assert_eq!(report.sha.as_ref(), Some(&sha));
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("could not record who made it")
                && warning.contains(&sha)),
        "{:?}",
        report.warnings
    );
    f.db.cleanup().await
}
