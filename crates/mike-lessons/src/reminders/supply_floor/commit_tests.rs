use uuid::Uuid;

use super::super::rows_tests::{ready_session_in_project, reply, shared_db, stub};
use super::*;
use crate::lesson_cache::assignment::take;
use crate::lesson_cache::{Draw, SelectionCall, SelectionEstimate, SelectionInputs};
use crate::llm::decisions::trace;
use crate::reminders::supply_floor::decided::Remembered;
use crate::reminders::supply_floor::rows_tests;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::seed_project;

fn row(lesson_id: i64, left_at: LeftAt, call: SelectionCall, draw: Option<Draw>) -> ConsideredRow {
    ConsideredRow {
        lesson_id,
        revision: 2,
        situational: false,
        left_at,
        score: 0.4,
        inputs: Some(SelectionInputs::default()),
        selection: Some(SelectionEstimate {
            useful: None,
            applicable: 0.5,
            call,
            fit: 12,
        }),
        draw,
    }
}

fn learned(drawn: bool) -> Option<Draw> {
    Some(Draw {
        stage: DrawStage::Learned,
        chance: 0.05,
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
    let ids = lessons(&persist, project, 5).await?;
    let server = stub(200, reply(&[])).await;
    let decider = rows_tests::decider(&server, &persist);
    let by_model = Assignment {
        attempt: Uuid::new_v4(),
        chance: 1.0,
    };
    remember_sent(&session, ids[0], Some(by_model));
    decided::remember(
        &session,
        0,
        [Remembered {
            lesson_id: ids[1],
            decision: Decided::KeptByFit,
            asked: None,
            assignment: None,
            near: None,
        }],
    );
    let rows = [
        row(ids[0], LeftAt::Chosen, SelectionCall::Ask, None),
        row(ids[1], LeftAt::Chosen, SelectionCall::Keep, None),
        row(ids[2], LeftAt::Unlikely, SelectionCall::Hold, learned(true)),
        row(
            ids[3],
            LeftAt::Unlikely,
            SelectionCall::Hold,
            learned(false),
        ),
        row(ids[4], LeftAt::Chosen, SelectionCall::Ask, None),
    ];
    commit_with(Some(decider), &session, &rows);

    let given = |lesson: i64| take(&session, lesson).assignment();
    assert_eq!(given(ids[0]), Some(by_model));
    let kept = given(ids[1]);
    assert!(kept.is_some_and(|kept| kept.attempt != by_model.attempt && kept.chance == 1.0));
    let drawn = given(ids[2]);
    assert_eq!(drawn.map(|drawn| drawn.chance), Some(0.05));
    assert_eq!(
        drawn.map(|drawn| drawn.attempt),
        kept.map(|kept| kept.attempt)
    );
    assert_eq!((given(ids[3]), given(ids[4])), (None, None));

    trace::settled(&persist).await;
    let attempt = kept.map(|kept| kept.attempt);
    let draws = draws_of(&persist, attempt, 2).await?;
    assert_eq!(draws, [(ids[2], true), (ids[3], false)]);
    let answered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.attempt_answers
          WHERE attempt_id = $1 AND method = 'learned' AND decides",
    )
    .bind(attempt)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(answered, 3);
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
    let rows = [row(
        ids[0],
        LeftAt::Unlikely,
        SelectionCall::Hold,
        learned(true),
    )];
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
