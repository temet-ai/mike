use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

use anyhow::{Context as _, Result, ensure};
use mike::store::persistence::PersistHandle;
use mike::store::test_support::{TestDbHandle, acquire_ephemeral_db};
use uuid::Uuid;

type Run = (String, String, Option<i32>, Option<String>);

struct Machine {
    db: TestDbHandle,
    persist: PersistHandle,
    machine: Uuid,
    home: tempfile::TempDir,
}

fn checkout() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

fn executable(path: &Path, body: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, format!("#!/bin/sh\n{body}\n"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

impl Machine {
    async fn with_alarms_of(job: &str, leased: bool, reason: &str) -> Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .context("MIKE_TEST_ADMIN_URL required")?;
        let persist = PersistHandle::connect(&db.database_url).await?;
        let machine = Uuid::new_v4();
        let home = tempfile::tempdir()?;
        let state = home.path().join(".local/state/mike");
        std::fs::create_dir_all(&state)?;
        std::fs::write(
            state.join("machine.json"),
            serde_json::json!({ "machine_uuid": machine }).to_string(),
        )?;
        let worker = format!("scheduled_job:{job}");
        sqlx::query(
            "INSERT INTO projects.machines (machine_uuid, name, host_name) VALUES ($1, 'm', 'm')",
        )
        .bind(machine)
        .execute(persist.pool())
        .await?;
        sqlx::query(
            "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at,
                                      expected_workers)
             VALUES ($1, $2, 'shared', now(), ARRAY[$3])",
        )
        .bind(machine)
        .bind(Uuid::new_v4())
        .bind(&worker)
        .execute(persist.pool())
        .await?;
        sqlx::query(
            "INSERT INTO state.workers (machine_uuid, worker, role, cadence_kind,
                                        record_interval_secs)
             VALUES ($1, $2, $3, 'every', 60)",
        )
        .bind(machine)
        .bind(&worker)
        .bind(leased.then_some(job))
        .execute(persist.pool())
        .await?;
        let reason = serde_json::json!({
            "text": reason, "times": 3,
            "since": chrono::Utc::now() - chrono::TimeDelta::hours(4),
            "last_at": chrono::Utc::now() - chrono::TimeDelta::hours(2),
        });
        let failing = serde_json::json!({
            "first_at": reason["since"], "last_at": reason["last_at"],
            "latest": [reason], "raised": [reason],
        });
        sqlx::query(
            "INSERT INTO jobs.runs (job_name, machine_uuid, trigger, started_at, finished_at,
                                    duration_ms, result_kind, exit_code, output_tail, failing)
             VALUES ($1, $2, 'schedule', now() - interval '2 hours', now() - interval '2 hours',
                     0, 'alarmed', 3, 'x', $3)",
        )
        .bind(job)
        .bind(machine)
        .bind(&failing)
        .execute(persist.pool())
        .await?;
        let made = Self {
            db,
            persist,
            machine,
            home,
        };
        ensure!(
            made.failing().await? == [job],
            "the alarm is there to begin with"
        );
        Ok(made)
    }

    async fn failing(&self) -> Result<Vec<String>> {
        let state = mike::mike_state::cache::read(&self.persist, Some(self.machine)).await?;
        let alerts = mike::mike_state::evaluate(
            &state,
            &mike::mike_state::Local::default(),
            chrono::Utc::now(),
        );
        let notices = alerts
            .notices
            .iter()
            .filter(|notice| notice.id == "job_failing")
            .count();
        ensure!(
            notices == state.failing.rows.len(),
            "a notice for each failing job"
        );
        Ok(state
            .failing
            .rows
            .iter()
            .map(|row| row.name.clone())
            .collect())
    }

    async fn new_runs(&self) -> Result<Vec<Run>> {
        Ok(sqlx::query_as(
            "SELECT r.trigger, r.result_kind, r.exit_code, p.body
               FROM jobs.runs r LEFT JOIN jobs.run_reports p ON p.run_id = r.id
              WHERE r.output_tail <> 'x' ORDER BY r.id",
        )
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn start(&self, program: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Output> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        Ok(tokio::process::Command::new(program)
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.home.path())
            .env("MIKE_BIN", crate::mike_program::mike_program()?)
            .env("MIKE_SCRIPTS_ROOT", checkout())
            .env("MIKE_DATABASE_URL", &self.db.database_url)
            .env("MIKE_PERSIST_ENABLED", "1")
            .env("AUDIT_NO_NOTIFY", "1")
            .envs(env.iter().copied())
            .current_dir(self.home.path())
            .stdin(std::process::Stdio::null())
            .output()
            .await?)
    }

    async fn mike(&self, args: &[&str], env: &[(&str, &str)]) -> Result<Output> {
        let program = PathBuf::from(crate::mike_program::mike_program()?);
        self.start(&program, args, env).await
    }

    async fn usage_audit(&self, env: &[(&str, &str)]) -> Result<Output> {
        self.start(&checkout().join("scripts/usage-audit.sh"), &[], env)
            .await
    }
}

fn said(output: &Output) -> String {
    format!(
        "{:?}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn manual(kind: &str, exit_code: i32, report: Option<&str>) -> Run {
    (
        "manual".to_owned(),
        kind.to_owned(),
        Some(exit_code),
        report.map(str::to_owned),
    )
}

fn needs_psql() -> Result<()> {
    let found = std::process::Command::new("psql")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    ensure!(
        found,
        "scripts/usage-audit.sh reads with psql, which is not on PATH"
    );
    Ok(())
}

#[tokio::test]
async fn a_good_promote_by_hand_clears_the_jobs_alarm() -> Result<()> {
    let at = Machine::with_alarms_of("learning_promote", false, "edited by hand: a").await?;
    let output = at.mike(&["learning", "promote"], &[]).await?;
    ensure!(output.status.success(), "{}", said(&output));
    assert_eq!(at.new_runs().await?, [manual("succeeded", 0, None)]);
    assert!(at.failing().await?.is_empty());
    at.db.cleanup().await
}

#[tokio::test]
async fn a_usage_audit_started_directly_is_recorded_once() -> Result<()> {
    needs_psql()?;
    let at = Machine::with_alarms_of("usage_audit", true, "mean context is high").await?;
    let output = at.usage_audit(&[]).await?;
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    let runs = at.new_runs().await?;
    let report = runs
        .first()
        .and_then(|run| run.3.clone())
        .context("the alarmed run kept its report")?;
    ensure!(report.contains("== ALARMS ==") && report.contains("eval: no metrics rollup for 36h"));
    assert_eq!(runs, [manual("alarmed", 1, Some(&report))]);
    assert_eq!(at.failing().await?, ["usage_audit"]);

    sqlx::query(
        "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of, finished_at)
         VALUES (current_date, 'v1', 'manual', now(), now())",
    )
    .execute(at.persist.pool())
    .await?;
    let output = at.usage_audit(&[]).await?;
    assert_eq!(output.status.code(), Some(0), "{}", said(&output));
    assert_eq!(
        at.new_runs().await?,
        [
            manual("alarmed", 1, Some(&report)),
            manual("succeeded", 0, None)
        ]
    );
    assert!(at.failing().await?.is_empty());
    at.db.cleanup().await
}

#[tokio::test]
async fn scheduled_partial_and_dry_runs_add_no_manual_row() -> Result<()> {
    needs_psql()?;
    let at = Machine::with_alarms_of("usage_audit", true, "mean context is high").await?;
    let bin = at.home.path().join("bin");
    executable(&bin.join("claude"), "exit 9")?;
    executable(
        &bin.join("curl"),
        r#"case "$*" in
  *project-reviews*) echo '{"since":"a","until":"b","entries":[],"next":null}' ;;
  *) echo '{"settings":[{"key":"memory_review.brief","value":"Read."}]}' ;;
esac"#,
    )?;
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let with_stubs = [("PATH", path.as_str())];
    let review = checkout().join("scripts/memory-review");
    let (scheduled, partial, dry_review, dry_promote) = tokio::try_join!(
        at.usage_audit(&[("MIKE_JOB_RUN", "usage_audit")]),
        at.usage_audit(&[("AUDIT_EVAL_ONLY", "1")]),
        at.start(&review, &["--dry-run"], &with_stubs),
        at.mike(&["learning", "promote", "--dry-run"], &[]),
    )?;
    assert_eq!(scheduled.status.code(), Some(1), "{}", said(&scheduled));
    assert_eq!(partial.status.code(), Some(1), "{}", said(&partial));
    assert!(dry_review.status.success(), "{}", said(&dry_review));
    assert!(dry_promote.status.success(), "{}", said(&dry_promote));
    assert_eq!(at.new_runs().await?, []);
    at.db.cleanup().await
}

#[tokio::test]
async fn an_exit_code_is_passed_on() -> Result<()> {
    let at = Machine::with_alarms_of("learning_promote", false, "edited by hand: a").await?;
    let folder = at.home.path().join("checkout");
    executable(
        &folder.join("scripts/learning-promote"),
        "echo \"$MIKE_JOB_RUN\"; echo 'edited by hand: b' >&2; exit 3",
    )?;
    let root = folder.display().to_string();
    let output = at
        .mike(&["job", "run", "learning_promote", "--root", &root], &[])
        .await?;
    assert_eq!(output.status.code(), Some(3), "{}", said(&output));
    assert_eq!(output.stdout, b"learning_promote\n");
    assert_eq!(output.stderr, b"edited by hand: b\n");
    assert_eq!(at.new_runs().await?, [manual("alarmed", 3, None)]);
    at.db.cleanup().await
}
