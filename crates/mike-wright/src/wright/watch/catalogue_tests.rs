use crate::store::persistence::wright_repo::WrightPersist as _;
use chrono::{Duration, Utc};
use serde_json::json;

use super::daily_pass_due;
use super::fixtures_tests::Db;
use crate::store::persistence::wright::NewCheck;
use crate::wright::{Probe, Source};

fn codes(cadences: &[&str]) -> Vec<String> {
    cadences.iter().map(|c| (*c).to_owned()).collect()
}

async fn due_names(db: &Db, cadences: &[&str]) -> anyhow::Result<Vec<String>> {
    due_when(db, cadences, false).await
}

async fn due_when(db: &Db, cadences: &[&str], fed: bool) -> anyhow::Result<Vec<String>> {
    Ok(db
        .handle
        .wright()
        .enabled_wright_checks(&codes(cadences), fed)
        .await?
        .into_iter()
        .map(|c| c.name)
        .collect())
}

#[tokio::test]
async fn every_source_has_at_least_one_seeded_check() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let checks = db.handle.wright().list_wright_checks().await?;
    for source in Source::ALL {
        assert!(
            checks.iter().any(|c| c.source == source.code()),
            "no check reads {}",
            source.code()
        );
    }
    db.cleanup().await
}

const READS_THE_STATE_NOW: [&str; 4] = [
    "lease_without_live_holder",
    "scoped_work_stuck",
    "setting_machine_cannot_run",
    "setting_no_machine_can_run",
];

#[tokio::test]
async fn every_seeded_query_is_a_bounded_read_with_its_window_in_params() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    for check in db.handle.wright().list_wright_checks().await? {
        if Probe::from_code(&check.probe) != Some(Probe::Sql) {
            assert!(check.query.is_none(), "{} must hold no query", check.name);
            continue;
        }
        let sql = check.query.unwrap_or_default();
        let trimmed = sql.trim_start().to_ascii_uppercase();
        assert!(
            trimmed.starts_with("WITH") || trimmed.starts_with("SELECT"),
            "{} must be a read",
            check.name
        );
        assert!(sql.contains("LIMIT 200"), "{} must be bounded", check.name);
        if READS_THE_STATE_NOW.contains(&check.name.as_str()) {
            continue;
        }
        assert!(
            sql.contains("make_interval") && sql.contains("$1"),
            "{} must read its window from params",
            check.name
        );
    }
    db.cleanup().await
}

#[tokio::test]
async fn due_runs_event_checks_on_the_regular_pass_and_slow_checks_daily() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let regular = due_names(&db, &["event", "regular"]).await?;
    assert!(regular.contains(&"request_failures".to_owned()));
    assert!(regular.contains(&"log_warnings".to_owned()));
    assert!(!regular.contains(&"cold_forks".to_owned()));
    assert_eq!(
        due_names(&db, &["event"]).await?,
        ["lease_without_live_holder", "request_failures"]
    );
    assert_eq!(
        due_names(&db, &["daily"]).await?,
        [
            "cold_forks",
            "corrections_without_result",
            "decisions_health",
            "scheduled_job_failures"
        ]
    );
    db.cleanup().await
}

#[tokio::test]
async fn a_disabled_check_is_not_due_and_a_new_check_is() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let Some(row) = db.handle.wright().wright_check("request_failures").await? else {
        anyhow::bail!("the seed must hold request_failures");
    };
    let mut off = NewCheck::from(row);
    off.enabled = false;
    db.handle.wright().replace_wright_check(&off).await?;
    assert_eq!(
        due_names(&db, &["event"]).await?,
        ["lease_without_live_holder"]
    );

    let mut added = off.clone();
    added.name = "extra_failures".to_owned();
    added.enabled = true;
    db.handle.wright().insert_wright_check(&added).await?;
    assert_eq!(
        due_names(&db, &["event"]).await?,
        ["extra_failures", "lease_without_live_holder"]
    );
    db.cleanup().await
}

async fn event_run(db: &Db, ago: &str, outcome: &str, subject: Option<&str>) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO wright.check_runs (check_name, source, cadence, started_at, finished_at,
                                        outcome, error, subject)
         VALUES ('lease_without_live_holder', 'workers', 'event', now(), now() - $1::interval, $2,
                 CASE WHEN $2 = 'unknown' THEN 'no answer' END, $3)",
    )
    .bind(ago)
    .bind(outcome)
    .bind(subject)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn an_event_check_leaves_the_five_minute_pass_only_while_healthy_fed_and_recent()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let lease = "lease_without_live_holder".to_owned();
    let due = async |fed| -> anyhow::Result<bool> {
        Ok(due_when(&db, &["event"], fed).await?.contains(&lease))
    };
    assert!(due(true).await?, "it has never run");
    event_run(&db, "61 minutes", "pass", None).await?;
    event_run(&db, "5 minutes", "pass", Some("rerank_nightly")).await?;
    assert!(due(true).await?, "the last whole run is over an hour old");
    event_run(&db, "4 minutes", "pass", None).await?;
    assert!(!due(true).await?);
    assert!(due(false).await?, "nothing would wake it");
    event_run(&db, "3 minutes", "unknown", Some("rerank_nightly")).await?;
    assert!(due(true).await?, "a run failed");
    event_run(&db, "2 minutes", "pass", None).await?;
    assert!(!due(true).await?);
    sqlx::query(
        "INSERT INTO wright.problems (check_name, source, scope, resource, state)
         VALUES ($1, 'workers', 'lease', 'rerank_nightly', 'open')",
    )
    .bind(&lease)
    .execute(db.handle.pool())
    .await?;
    assert!(due(true).await?, "its open problem has to close on time");
    db.cleanup().await
}

#[test]
fn daily_pass_due_once_per_utc_day() {
    let now = Utc::now();
    assert!(daily_pass_due(None, now));
    assert!(!daily_pass_due(Some(now), now));
    assert!(daily_pass_due(Some(now - Duration::days(1)), now));
}

#[tokio::test]
async fn the_seed_holds_every_check_with_its_thresholds_in_params() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let checks = db.handle.wright().list_wright_checks().await?;
    let names: Vec<&str> = checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "calls_without_session",
            "cold_forks",
            "corrections_without_result",
            "decisions_health",
            "hook_errors",
            "idle_polls",
            "injection_repeats",
            "judged_after_end",
            "lease_without_live_holder",
            "llm_role_errors",
            "log_errors",
            "log_warnings",
            "mcp_tool_errors",
            "page_client_errors",
            "prompt_cache_breaks",
            "reads_outpace_writes",
            "repeated_messages",
            "request_failures",
            "scheduled_job_failures",
            "scoped_work_stuck",
            "session_tool_errors",
            "setting_machine_cannot_run",
            "setting_no_machine_can_run",
            "slow_queries",
            "stale_launches",
            "steerers_evaluating",
            "steering_work_without_reader",
            "tool_contract_errors",
            "undelivered_mail",
            "vector_rows_off_record",
            "wright_engineer_runs",
            "wright_followups",
            "wright_repairs",
        ]
    );
    assert!(checks.iter().all(|c| c.enabled));
    let warnings = checks.iter().find(|c| c.name == "log_warnings");
    assert_eq!(
        warnings.map(|c| c.params.clone()),
        Some(json!({"level": "WARN", "min_minutes": 5, "repeats": 30, "window_minutes": 60}))
    );
    db.cleanup().await
}
