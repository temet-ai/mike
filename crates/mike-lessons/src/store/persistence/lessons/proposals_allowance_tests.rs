use std::time::Duration;

use super::{Fixture, OTHER_SESSION, SESSION, fixture, seed_verdict};
use crate::lesson_proposer::{ProposerDeps, ProposerSettings, corrections};
use crate::llm::limiter::CallLimiter;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::scoped_work::{Executor, execution};
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::proposal_claim::ProposalAllowance;
use crate::store::persistence::scoped_work::inputs::{Completion, Input};
use crate::store::persistence::state::boots::BootRow;
use crate::store::persistence::{PersistHandle, test_support};

const FLOOR: f32 = 0.7;
const THIRD_SESSION: &str = "00000000-0000-4000-8000-0000000000f3";
const FOURTH_SESSION: &str = "00000000-0000-4000-8000-0000000000f4";

pub(super) fn allowance(daily_limit: i64) -> ProposalAllowance {
    ProposalAllowance {
        min_confidence: FLOOR,
        daily_limit,
        reopens_secs: 600,
    }
}

async fn pause_until(db: &PersistHandle, secs_from_now: f64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE state.session_resource_pause SET until_at=now()+make_interval(secs=>$1)
          WHERE resource='allowance/lesson_proposer'",
    )
    .bind(secs_from_now)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub(super) async fn executor(db: &PersistHandle) -> anyhow::Result<Executor> {
    let machine = test_support::seed_machine(db.pool(), uuid::Uuid::new_v4()).await?;
    let boot_id = db
        .insert_boot(&BootRow {
            machine_uuid: machine,
            instance_id: uuid::Uuid::new_v4().to_string(),
            boot_generation: uuid::Uuid::new_v4(),
            build_version: "test".to_owned(),
            build_sha: "allowance-test".to_owned(),
            build_committed_at: None,
            migration_version: None,
            db_tier: "shared",
            open_links: serde_json::json!([]),
            boot_load_ms: 0,
        })
        .await?;
    Ok(Executor { machine, boot_id })
}

pub(super) async fn queue(db: &PersistHandle, session: &str, verdict: i64) -> anyhow::Result<()> {
    sqlx::query(
        "SELECT state.queue_session_input(
            (SELECT id FROM sessions.sessions WHERE session_uuid=$1::text::uuid),
            'lesson_proposer','correction',$2,NULL,NULL,now()-interval '1 second')",
    )
    .bind(session)
    .bind(verdict)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub(super) async fn clear_queue(db: &PersistHandle) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM state.session_work WHERE actor_kind='lesson_proposer'")
        .execute(db.pool())
        .await?;
    Ok(())
}

async fn counts(db: &PersistHandle) -> anyhow::Result<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*) FILTER (WHERE outcome='used_up'),
                count(*) FILTER (WHERE outcome='started'),
                count(*) FILTER (WHERE outcome='evidence_only') FROM state.allowance_claims",
    )
    .fetch_one(db.pool())
    .await?)
}

pub(super) async fn consumed(db: &PersistHandle) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(consumed),0)::bigint FROM memory.lesson_proposer_daily_budget",
    )
    .fetch_one(db.pool())
    .await?)
}

struct Fleet {
    machines: Vec<(PersistHandle, Executor)>,
}

impl Fleet {
    async fn of_four(fx: &Fixture) -> anyhow::Result<Self> {
        let mut machines = Vec::new();
        for _ in 0..4 {
            machines.push((fx.db.persist().await?, executor(&fx.handle).await?));
        }
        Ok(Self { machines })
    }

    async fn claim_at_once(&self, daily_limit: i64) -> anyhow::Result<Vec<Input>> {
        let [a, b, c, d] = self.machines.as_slice() else {
            anyhow::bail!("four machines");
        };
        let claim = |(db, executor): &(PersistHandle, Executor)| {
            let (db, executor) = (db.clone(), *executor);
            async move {
                db.eval()
                    .claim_proposal(executor, allowance(daily_limit))
                    .await
            }
        };
        let (a, b, c, d) = tokio::join!(claim(a), claim(b), claim(c), claim(d));
        Ok([a?, b?, c?, d?].into_iter().flatten().collect())
    }
}

pub(super) async fn propose(db: &PersistHandle, job: &Input, llm: &OpenRouterClient) -> Completion {
    let embedding = crate::analysis::EmbeddingService::new(&crate::analysis::EmbeddingConfig {
        enabled: false,
        url: "http://127.0.0.1:1".to_owned(),
        model: "test".to_owned(),
        chunk_max_chars: 1500,
        allow_remote: false,
    });
    let semantic = crate::semantic::SemanticConfig::default();
    let settings = ProposerSettings::default();
    let deps = ProposerDeps {
        persist: db,
        llm,
        embedding: &embedding,
        semantic: &semantic,
        settings: &settings,
        decisions: None,
    };
    execution::scoped(db, job, async {
        let report = corrections(&deps).await;
        if report.budget_exhausted {
            Completion::Wait("budget", 300)
        } else {
            Completion::Empty
        }
    })
    .await
}

pub(super) fn client(limiter: CallLimiter) -> anyhow::Result<OpenRouterClient> {
    Ok(OpenRouterClient::new_with_limiter(
        String::new(),
        "test-model".to_owned(),
        Some("http://127.0.0.1:1".to_owned()),
        None,
        std::sync::Arc::new(limiter),
    )?
    .with_role(LlmRole::LessonProposer))
}

pub(super) fn limiter() -> CallLimiter {
    CallLimiter::new(10, Duration::from_secs(60), 100, Duration::from_secs(3600))
}

async fn evidence_of(db: &PersistHandle, verdict: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM memory.lesson_proposal_evidence WHERE verdict_id=$1",
    )
    .bind(verdict)
    .fetch_one(db.pool())
    .await?)
}

async fn held(db: &PersistHandle) -> anyhow::Result<Vec<(String, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT standing,held_by FROM state.session_work_standing
          WHERE actor='lesson_proposer' ORDER BY standing,held_by",
    )
    .fetch_all(db.pool())
    .await?)
}

fn refused() -> (String, Option<String>) {
    ("refused".to_owned(), Some("daily_allowance".to_owned()))
}

#[tokio::test]
async fn a_spent_allowance_is_tried_once_for_all_sessions() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let db = &fx.handle;
    sqlx::query(
        "INSERT INTO sessions.sessions(session_uuid,project_id,first_seen,last_seen)
         SELECT u::uuid,$1,now(),now() FROM unnest($2::text[]) u",
    )
    .bind(fx.project_id)
    .bind(vec![THIRD_SESSION, FOURTH_SESSION])
    .execute(db.pool())
    .await?;
    let mut needing = vec![(SESSION, fx.verdict_id)];
    for session in [OTHER_SESSION, THIRD_SESSION, FOURTH_SESSION] {
        let seeded = seed_verdict(db, session, fx.project_id, 0.9, "resolved", true).await?;
        needing.push((session, seeded.verdict_id));
    }
    let unsure = seed_verdict(db, FOURTH_SESSION, fx.project_id, 0.5, "resolved", true).await?;
    clear_queue(db).await?;
    for (session, verdict) in &needing {
        queue(db, session, *verdict).await?;
    }
    queue(db, FOURTH_SESSION, unsure.verdict_id).await?;
    let fleet = Fleet::of_four(&fx).await?;

    let mut claimed = fleet.claim_at_once(0).await?;
    assert_eq!(counts(db).await?, (1, 0, 1));
    let Some(evidence) = claimed.pop() else {
        anyhow::bail!("the correction that needs no call was not claimed");
    };
    assert!(claimed.is_empty());
    assert_eq!(evidence.source_id, unsure.verdict_id);
    let done = propose(db, &evidence, &client(limiter())?).await;
    assert!(matches!(done, Completion::Accepted("proposal_evidence", _)));
    assert_eq!(evidence_of(db, unsure.verdict_id).await?, 1);
    assert_eq!(held(db).await?, vec![refused(); 4]);

    let later = seed_verdict(db, OTHER_SESSION, fx.project_id, 0.9, "resolved", true).await?;
    queue(db, OTHER_SESSION, later.verdict_id).await?;
    assert!(fleet.claim_at_once(0).await?.is_empty());
    assert_eq!(counts(db).await?, (1, 0, 1));
    let untouched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.session_work w JOIN sessions.sessions s ON s.id=w.session_id
          WHERE w.actor_kind='lesson_proposer' AND w.fence=0 AND s.session_uuid::text<>$1",
    )
    .bind(FOURTH_SESSION)
    .fetch_one(db.pool())
    .await?;
    assert_eq!(untouched, 3);

    pause_until(db, -1.0).await?;
    assert!(fleet.claim_at_once(0).await?.is_empty());
    assert_eq!(counts(db).await?, (2, 0, 1));

    pause_until(db, -1.0).await?;
    let started = fleet.claim_at_once(2).await?;
    assert_eq!(started.len(), 2);
    assert!(started.iter().all(|job| job.paid_call.is_some()));
    assert_ne!(started[0].claim.session_id(), started[1].claim.session_id());
    assert_eq!(counts(db).await?, (3, 2, 1));
    assert_eq!(consumed(db).await?, 2);
    fx.db.cleanup().await
}

#[tokio::test]
async fn low_confidence_evidence_is_recorded_while_the_allowance_is_paused() -> anyhow::Result<()> {
    let Some(fx) = fixture(FLOOR, "resolved", true).await? else {
        return Ok(());
    };
    let db = &fx.handle;
    let below = FLOOR - 0.001;
    let unsure = seed_verdict(db, OTHER_SESSION, fx.project_id, below, "resolved", true).await?;
    clear_queue(db).await?;
    queue(db, SESSION, fx.verdict_id).await?;
    queue(db, OTHER_SESSION, unsure.verdict_id).await?;
    pause_until(db, 3600.0).await?;
    let machine = executor(db).await?;
    let standings = vec![("ready".to_owned(), None), refused()];
    assert_eq!(held(db).await?, standings);
    let claim = || db.eval().claim_proposal(machine, allowance(40));
    let Some(job) = claim().await? else {
        anyhow::bail!("the correction below the floor was not claimed");
    };
    assert_eq!(job.source_id, unsure.verdict_id);
    assert!(job.paid_call.is_none());
    let done = propose(db, &job, &client(limiter())?).await;
    assert!(matches!(done, Completion::Accepted("proposal_evidence", _)));
    assert_eq!(evidence_of(db, unsure.verdict_id).await?, 1);
    assert!(claim().await?.is_none());
    assert_eq!(consumed(db).await?, 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn an_empty_call_limiter_does_not_pause_the_allowance() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let db = &fx.handle;
    clear_queue(db).await?;
    queue(db, SESSION, fx.verdict_id).await?;
    let machine = executor(db).await?;
    let Some(job) = db.eval().claim_proposal(machine, allowance(40)).await? else {
        anyhow::bail!("the correction was not claimed");
    };
    assert_eq!(consumed(db).await?, 1);
    let empty = limiter();
    empty.exhaust_rate();
    let waited = propose(db, &job, &client(empty)?).await;
    assert!(matches!(waited, Completion::Wait("budget", 300)));
    assert!(job.finish(db, waited).await?);
    assert_eq!(consumed(db).await?, 0);
    let paused: bool = sqlx::query_scalar(
        "SELECT until_at>now() FROM state.session_resource_pause
          WHERE resource='allowance/lesson_proposer'",
    )
    .fetch_one(db.pool())
    .await?;
    assert!(!paused);
    assert_eq!(counts(db).await?, (0, 1, 0));
    fx.db.cleanup().await
}
