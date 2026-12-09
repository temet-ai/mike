use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::sync::Mutex;

use chrono::{Duration, Utc};

use super::prompt::Answer;
use super::{JudgeError, SupplyJudge, judge_batch};
use crate::llm::LlmError;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{PendingVerdict, SuppliedLesson};

struct FakeJudge {
    answers: Mutex<Vec<Result<Answer, JudgeError>>>,
    seen: Mutex<Vec<String>>,
    without_model: bool,
}

impl FakeJudge {
    fn new(answers: Vec<Result<Answer, JudgeError>>) -> Self {
        Self {
            answers: Mutex::new(answers),
            seen: Mutex::new(Vec::new()),
            without_model: false,
        }
    }

    fn deciding_without_model(answers: Vec<Result<Answer, JudgeError>>) -> Self {
        Self {
            without_model: true,
            ..Self::new(answers)
        }
    }
}

impl SupplyJudge for FakeJudge {
    fn model(&self) -> &str {
        "fake-judge"
    }

    fn decides_without_model(&self) -> bool {
        self.without_model
    }

    async fn judge(&self, _item: &PendingVerdict, user: &str) -> Result<Answer, JudgeError> {
        if let Ok(mut seen) = self.seen.lock() {
            seen.push(user.to_owned());
        }
        self.answers
            .lock()
            .map_err(|_| JudgeError::Failed("poisoned".to_owned()))?
            .pop()
            .unwrap_or_else(|| Err(JudgeError::Failed("no answer left".to_owned())))
    }
}

fn answer(verdict: &str) -> Result<Answer, JudgeError> {
    Ok(Answer {
        verdict: verdict.to_owned(),
        rationale: format!("judged {verdict}"),
        evidence: String::new(),
    })
}

#[tokio::test]
async fn judge_batch_writes_one_verdict_per_supplied_item_and_skips_bad_answers()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    sqlx::query(
        "UPDATE memory.operator_turns SET user_prompt = 'fix the flaky test',
                final_assistant_text = 'Ran the narrow test first, it passes.'",
    )
    .execute(f.handle.pool())
    .await?;
    let lessons = [
        SuppliedLesson {
            lesson_id: f.lessons[0],
            route: "mod",
            score: Some(0.9),
        },
        SuppliedLesson {
            lesson_id: f.lessons[1],
            route: "mod",
            score: Some(0.2),
        },
    ];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    let judge = FakeJudge::new(vec![answer("maybe"), answer("used")]);
    let now = Utc::now() + Duration::hours(1);

    let pass = judge_batch(&f.handle, &judge, now).await;
    assert_eq!(
        (pass.judged, pass.failed, pass.database_failed),
        (1, 1, false)
    );
    let seen = judge
        .seen
        .lock()
        .map_err(|_| anyhow::anyhow!("poisoned"))?
        .clone();
    assert!(seen[0].contains("<<<memory (lesson, mod)>>>"));
    assert!(seen[0].contains("fix the flaky test"));

    let items = f
        .handle
        .lessons()
        .supplied_items_for_request(f.requests[0], 10, 0)
        .await?;
    let judged: Vec<_> = items.iter().filter_map(|i| i.verdict.clone()).collect();
    assert_eq!(judged, vec!["used".to_owned()]);
    let stored: String =
        sqlx::query_scalar("SELECT input_text FROM memory.supplied_item_verdicts LIMIT 1")
            .fetch_one(f.handle.pool())
            .await?;
    assert_eq!(
        stored, seen[0],
        "the exact input sent is stored with the verdict"
    );

    let second = FakeJudge::new(vec![answer("ignored")]);
    let pass = judge_batch(&f.handle, &second, now).await;
    assert_eq!(
        pass.judged, 1,
        "the item whose answer was refused is judged on the next pass"
    );
    let third = FakeJudge::new(vec![answer("used")]);
    assert_eq!(judge_batch(&f.handle, &third, now).await.judged, 0);
    Ok(())
}

async fn genuine_interactive_turns(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
             ended_on_version)
         SELECT id, session_id, 'test', now(), start_request_id, 'genuine', 'genuine',
                'none_session_settled', 'none_session_settled',
                0, 0, false, false, 'next_prompt', 'none', 'test'
           FROM memory.operator_turns
         ON CONFLICT (operator_turn_id) DO NOTHING",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE sessions.sessions SET kind = 'interactive', kind_rule = 'entrypoint_cli'
          WHERE kind IS NULL AND id IN (SELECT session_id FROM memory.operator_turns)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn record_standing_lessons_near_turn_attaches_once_only_when_standing_at_session_start()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let pool = f.handle.pool();
    let near = format!("[1{}]", ",0".repeat(767));
    let far = format!("[0,1{}]", ",0".repeat(766));
    sqlx::query(
        "UPDATE memory.lessons l
            SET embedding = u.vector::vector, embedding_model = 'm', embedded_at = now(),
                created_at = now() - interval '2 days'
           FROM unnest($1::bigint[], $2::text[]) AS u(id, vector)
          WHERE l.id = u.id",
    )
    .bind(&f.lessons[..2])
    .bind(vec![near.clone(), far])
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.lesson_routes (lesson_id, project_id, route, revision)
         SELECT id, project_id, 'standing', 1 FROM memory.lessons WHERE id = ANY($1)",
    )
    .bind(&f.lessons[..2])
    .execute(pool)
    .await?;
    genuine_interactive_turns(pool).await?;
    sqlx::query(
        "INSERT INTO memory.semantic_embedders
                (embedder_key, model, dim, chunk_max_chars, prefix_version, urls_seen,
                 canary_version, canary_vectors, status)
         VALUES ('m|768', 'm', 768, 1024, 'doc-prefix-v1', '{}', 'v1', '{}'::jsonb, 'retired')",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.semantic_items
                (kind, session_id, operator_turn_id, project_id, source_ref, text, text_chars,
                 embedding, embedder_key, vector_source, builder_version, effective_at)
         SELECT 'turn_prompt', t.session_id, t.id, s.project_id,
                'memory.operator_turns:' || t.id, 'fix it', 6, $1::text::vector,
                'm|768', 'embedded', 'test', now()
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id",
    )
    .bind(&near)
    .execute(pool)
    .await?;
    let from = Utc::now() - Duration::days(3);
    let before = Utc::now() + Duration::hours(1);

    let routed_after_start = f
        .handle
        .lessons()
        .record_standing_lessons(from, before)
        .await?;
    sqlx::query(
        "UPDATE memory.lesson_routes SET decided_at = now() - interval '1 day'
          WHERE lesson_id = ANY($1)",
    )
    .bind(&f.lessons[..2])
    .execute(pool)
    .await?;
    let first = f
        .handle
        .lessons()
        .record_standing_lessons(from, before)
        .await?;
    let second = f
        .handle
        .lessons()
        .record_standing_lessons(from, before)
        .await?;

    assert_eq!(
        routed_after_start, 0,
        "a lesson routed standing after the session started was not in its rules file"
    );
    assert_eq!(
        (first, second),
        (1, 0),
        "once for the session, the close lesson only"
    );
    let stored: (i64, String) =
        sqlx::query_as("SELECT lesson_id, route FROM memory.supplied_items")
            .fetch_one(pool)
            .await?;
    assert_eq!(stored, (f.lessons[0], "standing".to_owned()));
    Ok(())
}

#[tokio::test]
async fn judge_batch_waits_for_the_turn_to_settle() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let lessons = [SuppliedLesson {
        lesson_id: f.lessons[0],
        route: "proxy",
        score: None,
    }];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    let judge = FakeJudge::new(vec![answer("used")]);
    let pass = judge_batch(&f.handle, &judge, Utc::now()).await;
    assert_eq!(
        pass.judged, 0,
        "a turn closed under 30 minutes ago is not judged yet"
    );
    Ok(())
}

#[tokio::test]
async fn judge_batch_refused_item_with_decisions_left_judges_the_rest_and_waits_its_turn()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    sqlx::query("ALTER TABLE memory.supplied_items ALTER COLUMN id RESTART WITH 9000001")
        .execute(f.handle.pool())
        .await?;
    let lessons = [
        SuppliedLesson {
            lesson_id: f.lessons[0],
            route: "proxy",
            score: None,
        },
        SuppliedLesson {
            lesson_id: f.lessons[1],
            route: "proxy",
            score: None,
        },
    ];
    for request in [f.requests[0], f.requests[1]] {
        f.handle
            .lessons()
            .record_supplied_lessons(request, f.session, &lessons, Default::default())
            .await?;
    }
    let refused = Err(JudgeError::from(LlmError::RateLimited { limit: 30 }));
    let judge = FakeJudge::deciding_without_model(vec![
        answer("used"),
        answer("ignored"),
        answer("used"),
        refused,
    ]);
    let now = Utc::now() + Duration::hours(1);

    let pass = judge_batch(&f.handle, &judge, now).await;

    assert_eq!((pass.judged, pass.rate_limited), (3, true));
    let soon = FakeJudge::new(vec![answer("used")]);
    let again = judge_batch(&f.handle, &soon, now + Duration::minutes(10)).await;
    assert_eq!(
        again.judged, 0,
        "the refused item is set aside for two hours"
    );
    let later = FakeJudge::new(vec![answer("used")]);
    let after = judge_batch(&f.handle, &later, now + Duration::hours(3)).await;
    assert_eq!(after.judged, 1, "then it is judged");
    Ok(())
}

#[tokio::test]
async fn judge_batch_stops_at_the_first_rate_limit_and_leaves_the_rest_pending()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let lessons = [
        SuppliedLesson {
            lesson_id: f.lessons[0],
            route: "proxy",
            score: None,
        },
        SuppliedLesson {
            lesson_id: f.lessons[1],
            route: "proxy",
            score: None,
        },
    ];
    for request in [f.requests[0], f.requests[1]] {
        f.handle
            .lessons()
            .record_supplied_lessons(request, f.session, &lessons, Default::default())
            .await?;
    }
    let limited = Err(JudgeError::from(LlmError::RateLimited { limit: 30 }));
    let judge = FakeJudge::new(vec![
        answer("used"),
        limited,
        answer("used"),
        answer("ignored"),
    ]);
    let now = Utc::now() + Duration::hours(1);

    let pass = judge_batch(&f.handle, &judge, now).await;

    assert_eq!((pass.judged, pass.failed), (2, 0));
    assert!(pass.rate_limited);
    assert!(!pass.database_failed);
    let calls = judge
        .seen
        .lock()
        .map_err(|_| anyhow::anyhow!("poisoned"))?
        .len();
    assert_eq!(calls, 3, "no call is made after the limiter refused");
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM memory.supplied_item_verdicts")
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(
        stored, 2,
        "the refused item and the one after it stay pending"
    );
    Ok(())
}

#[test]
fn standing_window_reads_only_turns_closed_since_the_last_covered_pass() -> anyhow::Result<()> {
    use super::standing_window;
    let now = Utc::now();
    let before = now - Duration::minutes(super::SETTLE_MINUTES);
    let lookback = now - Duration::days(super::STANDING_LOOKBACK_DAYS);

    assert_eq!(standing_window(now, None), (lookback, before));

    let covered = before - Duration::minutes(10);
    let (from, until) = standing_window(now, Some(covered));
    assert_eq!(until, before);
    assert_eq!(
        from,
        covered - Duration::minutes(super::STANDING_OVERLAP_MINUTES)
    );
    anyhow::ensure!(
        until - from <= Duration::hours(2),
        "a pass ten minutes after the last one must not re-read the 3-day lookback: {from}..{until}"
    );

    let stale = now - Duration::days(30);
    assert_eq!(standing_window(now, Some(stale)), (lookback, before));
    let ahead = now + Duration::hours(1);
    assert_eq!(standing_window(now, Some(ahead)), (lookback, before));
    Ok(())
}

fn every_tick() -> Vec<super::Tick> {
    use super::{Pass, Tick};
    let all = [
        Tick::Off,
        Tick::NotLeader,
        Tick::NoClient,
        Tick::Ran(Pass::default()),
    ];
    for tick in all {
        match tick {
            Tick::Off | Tick::NotLeader | Tick::NoClient | Tick::Ran(_) => {}
        }
    }
    all.to_vec()
}

#[test]
fn closed_gate_with_judging_on_and_the_lease_held_opens_whatever_the_hour_or_traffic()
-> anyhow::Result<()> {
    use super::{Tick, closed_gate, skip_of};
    use crate::memory_workers::Skip;

    assert_eq!(closed_gate(true, true), None);
    assert_eq!(closed_gate(false, true), Some(Tick::Off));
    assert_eq!(closed_gate(false, false), Some(Tick::Off));
    assert_eq!(closed_gate(true, false), Some(Tick::NotLeader));

    for tick in every_tick() {
        let skip = skip_of(tick).err();
        anyhow::ensure!(
            !matches!(skip, Some(Skip::Busy | Skip::OutsideWindow)),
            "supply verdicts are side calls on the steerer key; {tick:?} must not wait on operator idleness or a night window"
        );
    }

    let passes_per_day = 86_400 / i64::try_from(super::TICK_INTERVAL.as_secs())?;
    let busy_day_supplies = 1_076;
    anyhow::ensure!(
        super::BATCH * passes_per_day >= 2 * busy_day_supplies,
        "{} passes of {} cannot keep up with {busy_day_supplies} supplies a day",
        passes_per_day,
        super::BATCH
    );
    Ok(())
}

#[tokio::test]
async fn supply_verdict_seeds_from_newest_verdict() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let lessons = [SuppliedLesson {
        lesson_id: f.lessons[0],
        route: "mod",
        score: Some(0.9),
    }];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    let judge = FakeJudge::new(vec![answer("used")]);
    judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;
    let newest: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT max(judged_at) FROM memory.supplied_item_verdicts")
            .fetch_one(f.handle.pool())
            .await?;
    assert!(newest.is_some(), "a verdict was written");
    let machine = crate::store::persistence::test_support::seed_machine(
        f.handle.pool(),
        uuid::Uuid::new_v4(),
    )
    .await?;
    f.handle.set_host_machine(machine);
    let record = crate::worker_state::record(Some(&f.handle), super::WORKER).await;
    assert_eq!(record.last_finished(), newest);
    Ok(())
}
