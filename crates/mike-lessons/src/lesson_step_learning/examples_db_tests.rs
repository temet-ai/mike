use serde_json::{Value, json};
use uuid::Uuid;

use super::examples::sync_lesson_step_examples;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::sessions::admit_test_session;
use crate::store::persistence::test_support::{TestDb, seed_project};

type Kept = (String, String, Option<String>, bool);

struct World {
    persist: PersistHandle,
    project: i64,
}

impl World {
    async fn delivery(&self, different: &Value) -> anyhow::Result<Uuid> {
        let session = Uuid::new_v4();
        let mut tx = self.persist.pool().begin().await?;
        let admitted =
            admit_test_session(&mut tx, &session.to_string(), Some(self.project), Some(1)).await?;
        tx.commit().await?;
        sqlx::query_scalar::<_, i64>(include_str!("seed_for_tests.sql"))
            .bind(admitted.session_id)
            .bind(self.project)
            .bind(different)
            .fetch_one(self.persist.pool())
            .await?;
        Ok(session)
    }

    async fn stands(&self, session: Uuid) -> anyhow::Result<Vec<bool>> {
        Ok(sqlx::query_scalar(
            "SELECT decisions.learning_example_stands(e.id)
               FROM decisions.learning_examples e JOIN sessions.sessions s ON s.id = e.session_id
              WHERE s.session_uuid = $1 ORDER BY e.id",
        )
        .bind(session)
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn kept(&self, session: Uuid) -> anyhow::Result<Vec<Kept>> {
        Ok(sqlx::query_as(
            "SELECT e.axis, e.target, e.incumbent, e.withdrawn
               FROM decisions.learning_examples e JOIN sessions.sessions s ON s.id = e.session_id
              WHERE s.session_uuid = $1
              ORDER BY e.id",
        )
        .bind(session)
        .fetch_all(self.persist.pool())
        .await?)
    }
}

fn row(target: &str, withdrawn: bool) -> Kept {
    let acted = Some("true".to_owned());
    ("step_*".to_owned(), target.to_owned(), acted, withdrawn)
}

const BROKEN: [(&str, &str); 10] = [
    ("another attempt sent it", r#"{"other_attempt": true}"#),
    ("nothing shows it arrived", r#"{"status": "intended"}"#),
    (
        "another wording was asked about",
        r#"{"asked_revision": "0"}"#,
    ),
    ("nobody knows what sent it", r#"{"decision_known": false}"#),
    ("a step lay between", r#"{"step_between": true}"#),
    ("the action came before it", r#"{"done_in": "step"}"#),
    (
        "a prompt asked for it",
        r#"{"question_set": "lesson_supply_v5"}"#,
    ),
    ("it came with a prompt", r#"{"given_at": "prompt"}"#),
    ("it can show one answer only", r#"{"both_ways": false}"#),
    (
        "a check by hand denies it",
        r#"{"by_hand": "not_applicable"}"#,
    ),
];

#[tokio::test]
async fn only_a_matched_delivery_with_later_actions_teaches_the_step_question() -> anyhow::Result<()>
{
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/srv/{}", Uuid::new_v4())).await?;
    let world = World { persist, project };
    let followed = world.delivery(&json!({})).await?;
    let done_later = world.delivery(&json!({ "done_in": "later" })).await?;
    let never_came_up = world.delivery(&json!({ "applied": false })).await?;
    let mut broken = Vec::new();
    for (why, different) in BROKEN {
        let session = world.delivery(&serde_json::from_str(different)?).await?;
        broken.push((why, session));
    }

    sync_lesson_step_examples(&world.persist).await?;
    assert_eq!(world.kept(followed).await?, vec![row("true", false)]);
    assert_eq!(world.kept(done_later).await?, vec![row("true", false)]);
    assert_eq!(world.kept(never_came_up).await?, vec![row("false", false)]);
    for session in [followed, done_later, never_came_up] {
        assert_eq!(world.stands(session).await?, vec![true]);
    }
    for (why, session) in broken {
        assert_eq!(world.kept(session).await?, Vec::new(), "{why}");
    }

    sqlx::query(
        "UPDATE memory.lessons l SET text = 'Before pushing, ask.'
           FROM memory.supplied_items i JOIN sessions.sessions s ON s.id = i.session_id
          WHERE i.lesson_id = l.id AND s.session_uuid = $1",
    )
    .bind(followed)
    .execute(world.persist.pool())
    .await?;
    sqlx::query(
        "UPDATE decisions.effects e SET status = 'not_delivered', receipt = NULL
           FROM memory.supplied_items i JOIN sessions.sessions s ON s.id = i.session_id
          WHERE e.attempt_id = i.decision_attempt AND s.session_uuid = $1",
    )
    .bind(done_later)
    .execute(world.persist.pool())
    .await?;
    sqlx::query(
        "DELETE FROM memory.lessons l USING memory.supplied_items i, sessions.sessions s
          WHERE i.lesson_id = l.id AND s.id = i.session_id AND s.session_uuid = $1",
    )
    .bind(never_came_up)
    .execute(world.persist.pool())
    .await?;
    assert_eq!(world.stands(followed).await?, vec![false], "reworded");
    assert_eq!(world.stands(never_came_up).await?, vec![false], "deleted");
    sync_lesson_step_examples(&world.persist).await?;
    for (session, was) in [
        (followed, "true"),
        (done_later, "true"),
        (never_came_up, "false"),
    ] {
        let taken_back = world.kept(session).await?;
        assert_eq!(taken_back, vec![row(was, false), row(was, true)]);
    }
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.learning_examples e
           JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = ANY($1) AND e.features <> '{}'",
    )
    .bind(vec![followed, done_later, never_came_up])
    .fetch_one(world.persist.pool())
    .await?;
    assert_eq!(left, 0, "the numbers go with the text they came from");
    db.cleanup().await
}
