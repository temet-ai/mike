use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DurationRound, TimeDelta, Utc};
use uuid::Uuid;

use super::writer;
use super::{MemoKind, Read, queue, session_memos};
use crate::held_blocks::{BlockKey, Carrier, Delivered};
use crate::lesson_cache::{LessonRelevance, LessonSnapshot};
use crate::llm::limiter::persist::{self as limiter, RATE, Saved};
use crate::llm::link_state;
use crate::llm::usage::LlmRole;
use crate::state_store::LinkRow;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

struct Reopen {
    persist: PersistHandle,
    machine: Uuid,
    relevance: Arc<LessonRelevance>,
    _db: TestDbHandle,
}

impl Reopen {
    async fn boot() -> anyhow::Result<Self> {
        let Some(db) = acquire_ephemeral_db().await? else {
            anyhow::bail!("MIKE_TEST_ADMIN_URL required");
        };
        let persist = db.persist().await?;
        queue().set_accepting(true);
        let relevance = Arc::new(LessonRelevance::default());
        session_memos().install_relevance(relevance.clone());
        session_memos().install_source(Arc::new(persist.clone()));
        Ok(Self {
            persist,
            machine: Uuid::new_v4(),
            relevance,
            _db: db,
        })
    }

    async fn flush(&self) {
        let sink = PgStateSink {
            persist: self.persist.clone(),
            machine: self.machine,
        };
        writer::flush_once(queue(), &sink, false).await;
        assert!(queue().is_empty(), "every accepted write is saved");
    }

    async fn restart_session_memos(&self) -> anyhow::Result<()> {
        session_memos().forget_all();
        let boot = self
            .persist
            .load_boot_memos(Utc::now() - TimeDelta::hours(24), 256)
            .await?;
        session_memos().fill_boot(boot.rows, &boot.primed, boot.held);
        Ok(())
    }
}

fn wall_ms(offset: TimeDelta) -> chrono::DateTime<Utc> {
    (Utc::now() + offset)
        .duration_trunc(TimeDelta::milliseconds(1))
        .unwrap_or_else(|_| Utc::now())
}

#[tokio::test]
async fn every_llm_link_reads_back_after_reopen() -> anyhow::Result<()> {
    let reopen = Reopen::boot().await?;
    let keys = [
        link_state::STEERING.to_owned(),
        link_state::CLAUDE_CLI.to_owned(),
        link_state::CLAUDE_ACCOUNT.to_owned(),
        link_state::DECISIONS.to_owned(),
        link_state::RERANK.to_owned(),
        link_state::SIDE_CALL_FALLBACK.to_owned(),
        link_state::role_key("judge"),
        link_state::provider_key("openrouter"),
        link_state::side_call_key("ollama/gemma"),
    ];
    for (n, key) in keys.iter().enumerate() {
        let failures = i32::try_from(n).unwrap_or(0) + 1;
        link_state::save(
            key,
            LinkRow {
                failures,
                failing_since: Some(wall_ms(TimeDelta::minutes(-5))),
                announced: n % 2 == 0,
                open_until: Some(wall_ms(TimeDelta::minutes(10))),
                cooldown_ms: Some(60_000),
                hold_until: None,
                hold_wait_ms: None,
                timeout_streak: failures,
                recent_calls: vec![wall_ms(TimeDelta::seconds(-30))],
                last_failure: Some(serde_json::json!({"kind": "transport"})),
            },
        );
    }
    let saved: Vec<(String, Option<LinkRow>)> = keys
        .iter()
        .map(|key| (key.clone(), link_state::get(key)))
        .collect();
    reopen.flush().await;
    let rows = reopen.persist.load_llm_links(reopen.machine).await?;
    assert_eq!(rows.len(), keys.len());
    link_state::restore(rows);
    for (key, before) in saved {
        assert!(before.is_some(), "{key} was saved");
        assert_eq!(
            link_state::get(&key),
            before,
            "{key} reads back after reopen"
        );
    }
    let open = link_state::open_links();
    assert_eq!(open.as_array().map(Vec::len), Some(keys.len()));
    Ok(())
}

#[tokio::test]
async fn claude_gate_and_provider_backoff_hold_after_reopen() -> anyhow::Result<()> {
    let reopen = Reopen::boot().await?;
    let provider = crate::llm::model_ref::Provider::OpenRouter;
    link_state::save(
        link_state::CLAUDE_CLI,
        LinkRow {
            failing_since: Some(wall_ms(TimeDelta::minutes(-1))),
            hold_until: Some(wall_ms(TimeDelta::minutes(10))),
            hold_wait_ms: Some(120_000),
            ..LinkRow::default()
        },
    );
    link_state::save(
        &link_state::provider_key(provider.as_str()),
        LinkRow {
            timeout_streak: 3,
            failing_since: Some(wall_ms(TimeDelta::minutes(-1))),
            ..LinkRow::default()
        },
    );
    reopen.flush().await;
    let rows = reopen.persist.load_llm_links(reopen.machine).await?;
    assert!(!crate::llm::claude::limit::GATE.holding(Instant::now()));
    assert_eq!(
        crate::llm::backoff::pause(provider),
        crate::llm::backoff::delay_for(0)
    );
    link_state::restore(rows);
    assert!(crate::llm::claude::limit::GATE.holding(Instant::now()));
    assert!(
        crate::llm::claude::limit::GATE
            .admit(Instant::now())
            .is_err()
    );
    assert_eq!(
        crate::llm::backoff::pause(provider),
        crate::llm::backoff::delay_for(3)
    );
    Ok(())
}

#[tokio::test]
async fn a_refused_claude_account_holds_after_reopen() -> anyhow::Result<()> {
    use crate::llm::LlmError;
    use crate::llm::claude::account::{HOLD, RETRY_EVERY};

    let reopen = Reopen::boot().await?;
    let began = wall_ms(TimeDelta::minutes(-10));
    let refused = || {
        Err(LlmError::AccountRefused {
            status: 403,
            ran: true,
            message: "a payment is past due".to_owned(),
        })
    };
    assert!(HOLD.settle(&refused(), began).is_some());
    assert!(HOLD.claim_retry(began, Some("org/a")).is_none());
    reopen.flush().await;
    let before = HOLD.current();
    let rows = reopen.persist.load_llm_links(reopen.machine).await?;
    assert_eq!(rows.len(), 1);
    HOLD.restore(&LinkRow::default());
    assert!(HOLD.admit().is_ok());

    link_state::restore(rows);
    assert_eq!(HOLD.current(), before);
    assert!(HOLD.admit().is_err());
    assert_eq!(HOLD.settle(&refused(), Utc::now()), None);
    let due = began + RETRY_EVERY;
    let early = due - TimeDelta::seconds(1);
    assert!(HOLD.claim_retry(early, Some("org/a")).is_none());
    assert!(HOLD.claim_retry(due, Some("org/a")).is_some());
    assert!(HOLD.claim_retry(due, Some("org/a")).is_none());
    Ok(())
}

#[tokio::test]
async fn a_limiter_window_reads_back_after_reopen() -> anyhow::Result<()> {
    let reopen = Reopen::boot().await?;
    let start = wall_ms(TimeDelta::seconds(-10));
    let role = LlmRole::ALL[0];
    limiter::save(
        &Saved {
            limiter: "global",
            window: RATE,
            start,
        },
        role,
        3,
    );
    reopen.flush().await;
    let rows = reopen.persist.load_limiter_windows(reopen.machine).await?;
    assert_eq!(rows.len(), 1);
    limiter::restore(rows);
    let Some(loaded) = limiter::load("global", RATE, Duration::from_secs(3_600), Instant::now())
    else {
        anyhow::bail!("the rate window did not come back");
    };
    assert_eq!(loaded.used[role.index()], 3);
    assert_eq!(loaded.start_wall, start);
    Ok(())
}

#[tokio::test]
async fn session_memos_and_held_lessons_read_back_through_the_boot_load() -> anyhow::Result<()> {
    let reopen = Reopen::boot().await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    assert!(
        session_memos()
            .prime(&id, Duration::from_secs(5))
            .await
            .known()
    );
    session_memos().put(&id, MemoKind::LessonScore, "41", 0.75_f32, None);
    let snapshot = LessonSnapshot::default();
    assert!(snapshot.mark_agent_lesson_injected(&id, "reviewer"));
    assert!(snapshot.mark_agent_lesson_served_by_client(&id, "planner"));
    let lesson = seed_lesson(&reopen.persist).await?;
    hold(&reopen.persist, session, lesson, Utc::now()).await?;
    reopen.flush().await;

    reopen.restart_session_memos().await?;
    assert!(
        session_memos().is_known(&id),
        "the boot load primes a recent session"
    );
    assert_eq!(
        crate::lesson_cache::scores::chosen_score(&id, 41),
        Some(f64::from(0.75_f32))
    );
    assert!(!LessonSnapshot::default().mark_agent_lesson_injected(&id, "reviewer"));
    assert!(LessonSnapshot::default().session_agent_lessons_served_by_client(&id));
    assert!(LessonSnapshot::default().agent_lesson_served_by_client(&id, "planner"));
    assert!(reopen.relevance.holdings().holds(&id, lesson, 1));
    assert_eq!(
        reopen.relevance.holdings().holds_known(&id, lesson, 1),
        Some(true)
    );
    Ok(())
}

#[tokio::test]
async fn a_session_older_than_a_day_comes_back_through_its_prime() -> anyhow::Result<()> {
    let reopen = Reopen::boot().await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    assert!(
        session_memos()
            .prime(&id, Duration::from_secs(5))
            .await
            .known()
    );
    session_memos().put(&id, MemoKind::LessonScore, "7", 0.5_f32, None);
    let lesson = seed_lesson(&reopen.persist).await?;
    hold(
        &reopen.persist,
        session,
        lesson,
        Utc::now() - TimeDelta::days(3),
    )
    .await?;
    reopen.flush().await;
    sqlx::query("UPDATE state.session_memos SET updated_at = now() - interval '3 days' WHERE session_uuid = $1")
        .bind(session)
        .execute(&reopen.persist.pool)
        .await?;

    reopen.restart_session_memos().await?;
    assert!(
        !session_memos().is_known(&id),
        "the boot load leaves an old session unprimed"
    );
    assert_eq!(
        reopen.relevance.holdings().holds_known(&id, lesson, 1),
        None
    );
    assert!(
        session_memos()
            .prime(&id, Duration::from_secs(5))
            .await
            .known()
    );
    assert_eq!(
        session_memos().get::<f32>(&id, MemoKind::LessonScore, "7"),
        Read::Known(Some(Arc::new(0.5)))
    );
    assert_eq!(
        reopen.relevance.holdings().holds_known(&id, lesson, 1),
        Some(true)
    );
    Ok(())
}

#[tokio::test]
async fn held_blocks_epoch_reads_back_after_reopen() -> anyhow::Result<()> {
    let reopen = Reopen::boot().await?;
    let session = Uuid::new_v4();
    let key = BlockKey {
        source: "workspace_briefing".to_owned(),
        sha256: "abc".to_owned(),
    };
    reopen
        .persist
        .record_injected_blocks(
            session,
            10,
            10,
            &[Delivered {
                key: key.clone(),
                carrier: Carrier::Proxy,
                repeat_of: None,
            }],
        )
        .await?;
    let rows = reopen
        .persist
        .recent_held_blocks(Utc::now() - TimeDelta::hours(24))
        .await?;
    assert_eq!(crate::held_blocks::restore_many(rows), 1);
    assert_eq!(
        crate::held_blocks::holds(&session.to_string(), &key),
        Some(true)
    );
    Ok(())
}

async fn seed_lesson(persist: &PersistHandle) -> anyhow::Result<i64> {
    let project = seed_project(&persist.pool, "/state-store/reopen").await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
         SELECT $1, k.id, 'Read the plan first', 2
           FROM memory.lesson_kinds k WHERE k.code = 'correction'
         RETURNING id",
    )
    .bind(project)
    .fetch_one(&persist.pool)
    .await?)
}

async fn hold(
    persist: &PersistHandle,
    session: Uuid,
    lesson: i64,
    at: chrono::DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_holdings (session_uuid, lesson_id, revision, route, held_at)
         VALUES ($1, $2, 1, 'proxy', $3)",
    )
    .bind(session)
    .bind(lesson)
    .bind(at)
    .execute(&persist.pool)
    .await?;
    Ok(())
}
