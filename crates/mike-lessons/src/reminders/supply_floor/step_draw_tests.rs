use uuid::Uuid;

use super::super::rows_tests::{decider, ready_session_in_project, reply, shared_db, stub};
use super::*;
use crate::session_state::{ContextCause, ContextRow, current};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, seed_project};

const CONTEXT: i64 = 31;

struct World {
    persist: PersistHandle,
    decider: Decider,
    session: String,
    session_id: i64,
    lessons: Vec<i64>,
    _db: TestDbHandle,
}

impl World {
    async fn with_lessons(count: usize) -> anyhow::Result<Self> {
        let db = shared_db().await?;
        let persist = db.persist().await?;
        let project = seed_project(persist.pool(), &format!("/draw/{}", Uuid::new_v4())).await?;
        let session = ready_session_in_project(&persist, project).await?;
        current::remember(
            &session,
            ContextRow {
                id: CONTEXT,
                began_at: chrono::Utc::now(),
                cause: ContextCause::First,
                summary_sha256: None,
            },
        );
        let session_id = persist
            .id_cache
            .session(&Uuid::parse_str(&session)?)
            .ok_or_else(|| anyhow::anyhow!("no session row"))?;
        let texts: Vec<String> = (0..count)
            .map(|n| format!("Check table {n} first."))
            .collect();
        let lessons = sqlx::query_scalar(
            "INSERT INTO memory.lessons (project_id, kind_id, text)
             SELECT $1, k.id, said FROM memory.lesson_kinds k CROSS JOIN unnest($2::text[]) said
              WHERE k.code = 'correction' RETURNING id",
        )
        .bind(project)
        .bind(&texts)
        .fetch_all(persist.pool())
        .await?;
        let server = stub(200, reply(&[])).await;
        Ok(Self {
            decider: decider(&server, &persist),
            persist,
            session,
            session_id,
            lessons,
            _db: db,
        })
    }

    fn drawing(&self, chance: f64) -> Drawing<'_> {
        Drawing {
            session: &self.session,
            session_id: Some(self.session_id),
            context_id: CONTEXT,
            attempt: Some(Uuid::new_v4()),
            share: Share::of(chance).in_any_situation(),
        }
    }

    fn held(&self) -> Vec<Held> {
        let held = |id: &i64| Held {
            lesson_id: *id,
            revision: 1,
            situational: false,
        };
        self.lessons.iter().map(held).collect()
    }

    fn dice(&self, lesson_id: i64) -> f64 {
        draw_at_a_step(&self.session, CONTEXT, lesson_id)
    }

    async fn stored(&self) -> anyhow::Result<Vec<(i64, String, bool, i32)>> {
        Ok(sqlx::query_as(
            "SELECT lesson_id, stage, drawn, lesson_revision FROM decisions.lesson_draws
              WHERE session_id = $1 ORDER BY lesson_id",
        )
        .bind(self.session_id)
        .fetch_all(self.persist.pool())
        .await?)
    }
}

#[tokio::test]
async fn a_held_lesson_is_drawn_once_in_a_context_and_the_kept_side_is_recorded_too()
-> anyhow::Result<()> {
    let world = World::with_lessons(2).await?;
    let dice: Vec<f64> = world.lessons.iter().map(|id| world.dice(*id)).collect();
    let between = f64::midpoint(dice[0], dice[1]);
    let expected: Vec<Entered> = world
        .lessons
        .iter()
        .zip(&dice)
        .map(|(id, dice)| Entered {
            lesson_id: *id,
            chance: between,
            drawn: *dice < between,
        })
        .collect();
    let first = world
        .drawing(between)
        .enter(&world.decider, &world.held())
        .await;
    assert_eq!(first, expected);
    assert_eq!(first.iter().filter(|one| one.drawn).count(), 1);

    let at_the_next_step = world
        .drawing(between)
        .enter(&world.decider, &world.held())
        .await;
    assert_eq!(at_the_next_step, []);
    let stored: Vec<_> = expected
        .iter()
        .map(|one| (one.lesson_id, "step".to_owned(), one.drawn, 1))
        .collect();
    assert_eq!(world.stored().await?, stored);

    let by_another_mike: Vec<DrawRow> = world
        .lessons
        .iter()
        .map(|id| DrawRow {
            attempt_id: Uuid::new_v4(),
            lesson_id: *id,
            session_id: world.session_id,
            lesson_revision: Some(1),
            context_id: CONTEXT,
            stage: DrawStage::Step.code(),
            chance: between,
            drawn: true,
        })
        .collect();
    let got_in = world
        .persist
        .lessons()
        .record_step_draws(&by_another_mike)
        .await?;
    assert_eq!(got_in, Vec::<i64>::new());
    Ok(())
}

#[tokio::test]
async fn two_steps_at_once_draw_a_lesson_only_once() -> anyhow::Result<()> {
    let world = World::with_lessons(1).await?;
    let sure = f64::midpoint(world.dice(world.lessons[0]), 1.0);
    let (one, other) = (world.drawing(sure), world.drawing(sure));
    let held = world.held();
    let (first, second) = tokio::join!(
        one.enter(&world.decider, &held),
        other.enter(&world.decider, &held),
    );
    assert_eq!(first.len() + second.len(), 1);
    assert!(first.iter().chain(&second).all(|entered| entered.drawn));
    assert_eq!(world.stored().await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_lesson_from_a_prompt_draw_or_with_new_words_is_not_drawn_at_a_step() -> anyhow::Result<()>
{
    let world = World::with_lessons(2).await?;
    let at_a_prompt = DrawRow {
        attempt_id: Uuid::new_v4(),
        lesson_id: world.lessons[0],
        session_id: world.session_id,
        lesson_revision: Some(1),
        context_id: CONTEXT,
        stage: DrawStage::Model.code(),
        chance: 0.05,
        drawn: false,
    };
    world
        .persist
        .lessons()
        .record_lesson_draws(&[at_a_prompt])
        .await?;
    sqlx::query("UPDATE memory.lessons SET text = 'Check every table.' WHERE id = $1")
        .bind(world.lessons[1])
        .execute(world.persist.pool())
        .await?;
    let entered = world
        .drawing(0.5)
        .enter(&world.decider, &world.held())
        .await;
    assert_eq!(entered, []);
    let stages: Vec<String> = world.stored().await?.into_iter().map(|row| row.1).collect();
    assert_eq!(stages, ["model"]);
    Ok(())
}

#[tokio::test]
async fn nothing_is_drawn_that_could_not_be_followed() -> anyhow::Result<()> {
    let world = World::with_lessons(1).await?;
    let whole = world.drawing(0.5);
    for (why, drawing) in [
        (
            "no attempt",
            Drawing {
                attempt: None,
                ..whole
            },
        ),
        (
            "no session row",
            Drawing {
                session_id: None,
                ..whole
            },
        ),
        (
            "no context",
            Drawing {
                context_id: 0,
                ..whole
            },
        ),
        (
            "no share",
            Drawing {
                share: Share::default(),
                ..whole
            },
        ),
    ] {
        let entered = drawing.enter(&world.decider, &world.held()).await;
        assert_eq!(entered, [], "{why}");
    }
    assert_eq!(world.stored().await?, []);
    Ok(())
}
