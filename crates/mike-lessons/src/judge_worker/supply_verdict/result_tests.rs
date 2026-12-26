use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;

use super::super::{Pass, SUPPLY_VERDICT, WORKER};
use super::{PassResult, result_of, write_result};
use crate::state_store::WriteQueue;
use crate::worker_state::{Cadence, DueReason, RunResult, Skip, WorkerRecord, WorkerSpec};

fn ran(pass: &Pass) -> anyhow::Result<RunResult> {
    match result_of(pass) {
        PassResult::Ran(result) => Ok(result),
        PassResult::Refused(refusal) => anyhow::bail!("refused: {refusal:?}"),
    }
}

#[test]
fn pass_result_without_eligible_rows_is_idle() -> anyhow::Result<()> {
    let idle = Pass::default();
    assert!(idle.is_empty());
    let result = ran(&idle)?;
    assert_eq!((result.reason, result.error), (None, None));
    assert!(!result.useful);
    Ok(())
}

#[test]
fn pass_result_after_a_failed_selection_carries_its_error() -> anyhow::Result<()> {
    let mut pass = Pass::default();
    pass.storage_failed("relation does not exist".to_owned());
    let result = ran(&pass)?;
    assert_eq!(result.error.as_deref(), Some("relation does not exist"));
    assert!(!result.useful);
    Ok(())
}

#[test]
fn pass_result_after_a_provider_refusal_waits_for_quota() {
    let mut pass = Pass::default();
    pass.refused("402: out of credit".to_owned());
    let PassResult::Refused(refusal) = result_of(&pass) else {
        panic!("a refusal with nothing stored must read as waiting for quota");
    };
    assert_eq!(refusal.skip, Skip::UsageLimited);
    assert_eq!(refusal.detail.as_deref(), Some("402: out of credit"));
}

#[test]
fn pass_result_with_unsure_answers_and_one_refused_item_is_a_run() -> anyhow::Result<()> {
    let mut pass = Pass {
        unresolved: 3,
        ..Pass::default()
    };
    pass.refused("claude is limited".to_owned());
    let result = ran(&pass)?;
    assert_eq!(result.counts["unresolved"], 3);
    assert_eq!(result.reason.as_deref(), Some("usage_limited"));
    Ok(())
}

#[test]
fn pass_result_with_one_stored_verdict_shows_what_stopped_it() -> anyhow::Result<()> {
    let mut failed = Pass {
        judged: 1,
        ..Pass::default()
    };
    failed.storage_failed("completion: connection closed".to_owned());
    let result = ran(&failed)?;
    assert!(result.useful);
    assert_eq!(result.counts["judged"], 1);
    assert_eq!(
        result.error.as_deref(),
        Some("completion: connection closed")
    );

    let mut limited = Pass {
        judged: 1,
        ..Pass::default()
    };
    limited.refused("rate limited".to_owned());
    let result = ran(&limited)?;
    assert!(result.useful);
    assert_eq!(result.reason.as_deref(), Some("usage_limited"));
    Ok(())
}

#[test]
fn pass_result_with_only_failed_or_unsure_answers_says_nothing_stored() -> anyhow::Result<()> {
    for pass in [
        Pass {
            failed: 2,
            ..Pass::default()
        },
        Pass {
            unresolved: 2,
            ..Pass::default()
        },
    ] {
        let result = ran(&pass)?;
        assert_eq!(result.reason.as_deref(), Some("nothing_stored"));
        assert!(!result.useful);
        assert!(!pass.is_empty());
    }
    Ok(())
}

#[test]
fn pass_result_with_only_historical_verdicts_is_not_useful() -> anyhow::Result<()> {
    let history = Pass {
        rejudged: 3,
        historical_unresolved: 1,
        historical_failed: 1,
        ..Pass::default()
    };
    let result = ran(&history)?;
    assert!(!result.useful);
    assert_eq!(result.reason, None);
    assert_eq!(result.counts["rejudged"], 3);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn quiet_supply_passes_are_written_as_often_as_before() {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    let two_seconds = Duration::from_secs(2);
    let spec = WorkerSpec::new(SUPPLY_VERDICT, Cadence::Every(two_seconds));
    let record = WorkerRecord::writing_to(spec, queue.clone());
    let mut writes = 0;
    for _ in 0..75 {
        write_result(&record, &Pass::default(), DueReason::Scheduled).await;
        writes += queue.drained_for_tests();
        tokio::time::advance(two_seconds).await;
    }
    assert_eq!(writes, 5);
    let counts = record.counts_for_tests();
    assert_eq!((counts.runs, counts.empty_runs), (75, 75));

    let mut broken = Pass::default();
    broken.storage_failed("could not list items".to_owned());
    write_result(&record, &broken, DueReason::Scheduled).await;
    assert_eq!(queue.drained_for_tests(), 1);
    let row = record.row();
    assert_eq!(row.last_outcome.as_deref(), Some("failed"));
    assert_eq!(row.last_error.as_deref(), Some("could not list items"));
}

#[tokio::test]
async fn supply_verdict_result_reaches_the_state_reader() -> anyhow::Result<()> {
    use crate::store::persistence::test_support::{TestDb, seed_machine};

    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    let machine = seed_machine(persist.pool(), uuid::Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    let boot: i64 = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at, known_roles)
         VALUES ($1, $2, 'shared', now(), ARRAY['supply_verdict']) RETURNING id",
    )
    .bind(machine)
    .bind(uuid::Uuid::new_v4())
    .fetch_one(persist.pool())
    .await?;
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    let read = async |pass: &Pass| -> anyhow::Result<_> {
        write_result(&record, pass, DueReason::Scheduled).await;
        let row = crate::store::persistence::state::workers::WorkerRow {
            boot_id: Some(boot),
            updated_at: Some(Utc::now()),
            ..record.row()
        };
        persist.upsert_worker_rows(machine, &[row]).await?;
        persist
            .read_worker_roles()
            .await?
            .into_iter()
            .find(|role| role.role == SUPPLY_VERDICT)
            .ok_or_else(|| anyhow::anyhow!("no supply_verdict role"))
    };

    let mut partial = Pass {
        judged: 1,
        ..Pass::default()
    };
    partial.storage_failed("completion: connection closed".to_owned());
    let first = read(&partial).await?;
    let result = first.last_result.unwrap_or_default();
    assert_eq!(result["counts"]["judged"], 1);
    assert_eq!(result["error"], "completion: connection closed");
    let stored_at = first.last_useful_at;
    assert!(stored_at.is_some());

    let unsure = Pass {
        unresolved: 2,
        rejudged: 1,
        ..Pass::default()
    };
    let second = read(&unsure).await?;
    assert_eq!(
        second.last_result.unwrap_or_default()["reason"],
        "nothing_stored"
    );
    assert_eq!(second.last_useful_at, stored_at);

    let mut waiting = Pass::default();
    waiting.refused("402: out of credit".to_owned());
    let third = read(&waiting).await?;
    assert_eq!(third.status, "quota_wait");
    assert_eq!(third.skip_detail.as_deref(), Some("402: out of credit"));
    assert_eq!(third.last_useful_at, stored_at);
    db.cleanup().await
}
