use crate::lesson_cache::assignment::SentBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::sync::Mutex;

use chrono::{Duration, Utc};

use super::prompt::Answer;
use super::{JudgeError, SupplyJudge, judge_batch};
use crate::llm::LlmError;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{PendingVerdict, SuppliedLesson};

pub(super) struct FakeJudge {
    answers: Mutex<Vec<Result<Answer, JudgeError>>>,
    seen: Mutex<Vec<String>>,
    without_model: bool,
}

impl FakeJudge {
    pub(super) fn new(answers: Vec<Result<Answer, JudgeError>>) -> Self {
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

    async fn judge(
        &self,
        _item: &PendingVerdict,
        user: &str,
        _purpose: super::Purpose,
    ) -> Result<super::Judgment, JudgeError> {
        if let Ok(mut seen) = self.seen.lock() {
            seen.push(user.to_owned());
        }
        self.answers
            .lock()
            .map_err(|_| JudgeError::Failed("poisoned".to_owned()))?
            .pop()
            .unwrap_or_else(|| Err(JudgeError::Failed("no answer left".to_owned())))
            .map(super::Judgment::Label)
    }
}

pub(super) fn answer(verdict: &str) -> Result<Answer, JudgeError> {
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
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
        },
        SuppliedLesson {
            lesson_id: f.lessons[1],
            route: "mod",
            score: Some(0.2),
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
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
    let pass = judge_batch(&f.handle, &second, now + Duration::minutes(31)).await;
    assert_eq!(
        pass.judged, 1,
        "the item whose answer failed is judged after its retry wait"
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

async fn session_with_turns(pool: &sqlx::PgPool, project: i64) -> anyhow::Result<uuid::Uuid> {
    let session = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(session)
    .bind(project)
    .execute(pool)
    .await?;
    crate::store::persistence::test_support::seed_session_turns(
        pool,
        &session.to_string(),
        project,
        2,
    )
    .await?;
    Ok(session)
}

async fn first_request(pool: &sqlx::PgPool, session: uuid::Uuid) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT min(r.id) FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id WHERE s.session_uuid = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

async fn every_turn_near(pool: &sqlx::PgPool, lessons: &[i64]) -> anyhow::Result<()> {
    let near = format!("[1{}]", ",0".repeat(767));
    sqlx::query(
        "UPDATE memory.lessons SET embedding = $2::text::vector, embedding_model = 'm',
                embedded_at = now() WHERE id = ANY($1)",
    )
    .bind(lessons)
    .bind(&near)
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
    Ok(())
}

#[tokio::test]
async fn record_standing_lessons_only_for_lessons_the_session_carried() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let pool = f.handle.pool();
    let (carried, not_carried) = (f.lessons[0], f.lessons[1]);
    let project: i64 =
        sqlx::query_scalar("SELECT project_id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(f.session)
            .fetch_one(pool)
            .await?;
    let other_project =
        crate::store::persistence::test_support::seed_project(pool, "/supplied-items/other")
            .await?;
    let same_project_without_file = session_with_turns(pool, project).await?;
    let other_project_with_file = session_with_turns(pool, other_project).await?;
    every_turn_near(pool, &f.lessons).await?;
    for session in [f.session, other_project_with_file] {
        let request = first_request(pool, session).await?;
        f.handle
            .lessons()
            .record_standing_seen(request, session, &[carried])
            .await?;
    }
    let from = Utc::now() - Duration::days(3);
    let before = Utc::now() + Duration::hours(1);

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
        (first, second),
        (2, 0),
        "once per carrying session, the carried lesson only"
    );
    let stored: Vec<(uuid::Uuid, i64, String)> = sqlx::query_as(
        "SELECT s.session_uuid, i.lesson_id, i.route FROM memory.supplied_items i
           JOIN sessions.sessions s ON s.id = i.session_id ORDER BY s.id",
    )
    .fetch_all(pool)
    .await?;
    let standing = "standing".to_owned();
    assert_eq!(
        stored,
        vec![
            (f.session, carried, standing.clone()),
            (other_project_with_file, carried, standing),
        ],
        "no row for {not_carried}, none for {same_project_without_file}"
    );
    Ok(())
}

#[tokio::test]
async fn judge_batch_waits_for_the_turn_to_settle() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let lessons = [SuppliedLesson {
        lesson_id: f.lessons[0],
        route: "proxy",
        score: None,
        choice: None,
        supplies: None,
        sent_by: SentBy::NoDecision,
        as_sent: None,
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
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
        },
        SuppliedLesson {
            lesson_id: f.lessons[1],
            route: "proxy",
            score: None,
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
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
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
        },
        SuppliedLesson {
            lesson_id: f.lessons[1],
            route: "proxy",
            score: None,
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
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

#[tokio::test]
async fn supply_verdict_seeds_from_newest_verdict() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let lessons = [SuppliedLesson {
        lesson_id: f.lessons[0],
        route: "mod",
        score: Some(0.9),
        choice: None,
        supplies: None,
        sent_by: SentBy::NoDecision,
        as_sent: None,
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
