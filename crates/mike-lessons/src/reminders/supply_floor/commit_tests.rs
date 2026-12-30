use uuid::Uuid;

use super::super::rows_tests::{ready_session_in_project, reply, shared_db, stub};
use super::*;
use crate::lesson_cache::assignment::take;
use crate::lesson_cache::{Draw, SelectionInputs};
use crate::llm::decisions::trace;
use crate::reminders::supply_floor::decided::Remembered;
use crate::reminders::supply_floor::rows_tests;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::seed_project;

fn row(lesson_id: i64, left_at: LeftAt, draw: Option<Draw>) -> ConsideredRow {
    ConsideredRow {
        lesson_id,
        revision: 2,
        situational: false,
        left_at,
        score: 0.4,
        inputs: Some(SelectionInputs::default()),
        draw,
    }
}

fn too_weak(drawn: bool) -> Option<Draw> {
    Some(Draw {
        stage: DrawStage::Match,
        chance: 0.005,
        drawn,
    })
}

async fn lessons(persist: &PersistHandle, project: i64, count: usize) -> anyhow::Result<Vec<i64>> {
    let mut ids = Vec::new();
    for n in 0..count {
        ids.push(
            sqlx::query_scalar(
                "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
                 SELECT $1, k.id, 'lesson ' || $2, s.id
                   FROM memory.lesson_kinds k, memory.lesson_stages s
                  WHERE k.code = 'correction' AND s.code = 'daily'
                 RETURNING id",
            )
            .bind(project)
            .bind(i64::try_from(n)?)
            .fetch_one(persist.pool())
            .await?,
        );
    }
    Ok(ids)
}

fn remember_sent(session: &str, lesson_id: i64, assignment: Option<Assignment>) {
    let sent = Remembered {
        lesson_id,
        decision: Decided::Sent,
        asked: None,
        assignment,
        near: None,
    };
    decided::remember(session, 0, [sent]);
}

#[tokio::test]
async fn each_lesson_that_goes_out_carries_the_decision_that_sent_it() -> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/commit/{}", Uuid::new_v4())).await?;
    let session = ready_session_in_project(&persist, project).await?;
    let ids = lessons(&persist, project, 4).await?;
    let server = stub(200, reply(&[])).await;
    let decider = rows_tests::decider(&server, &persist);
    let by_model = Assignment {
        attempt: Uuid::new_v4(),
        chance: 1.0,
    };
    remember_sent(&session, ids[0], Some(by_model));
    let rows = [
        row(ids[0], LeftAt::Chosen, None),
        row(ids[1], LeftAt::BelowFloor, too_weak(true)),
        row(ids[2], LeftAt::BelowFloor, too_weak(false)),
        row(ids[3], LeftAt::Chosen, None),
    ];
    commit_with(Some(decider), &session, &rows);

    let given = |lesson: i64| take(&session, lesson).assignment();
    assert_eq!(given(ids[0]), Some(by_model));
    let drawn = given(ids[1]);
    assert!(drawn.is_some_and(|one| one.attempt != by_model.attempt && one.chance == 0.005));
    assert_eq!((given(ids[2]), given(ids[3])), (None, None));

    trace::settled(&persist).await;
    let attempt = drawn.map(|one| one.attempt);
    let draws = draws_of(&persist, attempt, 2).await?;
    assert_eq!(draws, [(ids[1], true), (ids[2], false)]);
    let settled: (String, i64) = sqlx::query_as(
        "SELECT min(method), count(*) FROM decisions.attempt_answers
          WHERE attempt_id = $1 AND decides",
    )
    .bind(attempt)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(settled, ("rule".to_owned(), 2));
    assert!(rows_tests::asked_bodies(&server).await.is_empty());
    Ok(())
}

async fn draws_of(
    persist: &PersistHandle,
    attempt: Option<Uuid>,
    wanted: usize,
) -> anyhow::Result<Vec<(i64, bool)>> {
    let read = async {
        loop {
            let found: Vec<(i64, bool)> = sqlx::query_as(
                "SELECT lesson_id, drawn FROM decisions.lesson_draws
                  WHERE attempt_id = $1 ORDER BY lesson_id",
            )
            .bind(attempt)
            .fetch_all(persist.pool())
            .await?;
            if found.len() >= wanted {
                return anyhow::Ok(found);
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), read).await?
}

#[tokio::test]
async fn a_session_that_is_left_alone_gets_no_draw_and_no_assignment() -> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/commit/{}", Uuid::new_v4())).await?;
    let session = ready_session_in_project(&persist, project).await?;
    let id: i64 = sqlx::query_scalar(
        "UPDATE sessions.sessions SET kind = 'print' WHERE session_uuid = $1::uuid RETURNING id",
    )
    .bind(&session)
    .fetch_one(persist.pool())
    .await?;
    crate::session_state::actors::calls::remember(persist.actor_views(&[id]).await?);
    let ids = lessons(&persist, project, 1).await?;
    let server = stub(200, reply(&[])).await;
    let rows = [row(ids[0], LeftAt::BelowFloor, too_weak(true))];
    commit_with(
        Some(rows_tests::decider(&server, &persist)),
        &session,
        &rows,
    );
    assert_eq!(
        take(&session, ids[0]),
        crate::lesson_cache::assignment::SentBy::NoDecision
    );
    trace::settled(&persist).await;
    let recorded: i64 =
        sqlx::query_scalar("SELECT count(*) FROM decisions.opportunities WHERE session_id = $1")
            .bind(id)
            .fetch_one(persist.pool())
            .await?;
    assert_eq!(recorded, 0);
    Ok(())
}
