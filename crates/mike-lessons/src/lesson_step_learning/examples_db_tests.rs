use serde_json::{Value, json};
use uuid::Uuid;

use super::examples::sync_lesson_step_examples;
use crate::lesson_receipts::candidates::tests::{hold, read_as};
use crate::lesson_receipts::sweep_tests::bash;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::tests::Fixture;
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

const HELD: &str = "Before deploying, read the log.";

type FromHold = (String, String, String, Option<String>, bool, bool);

async fn from_holds(f: &Fixture) -> anyhow::Result<Vec<FromHold>> {
    Ok(sqlx::query_as(
        "SELECT e.axis, e.source, e.target, e.incumbent, e.withdrawn,
                EXISTS (SELECT 1 FROM decisions.items n WHERE n.item_key = e.item_key AND n.axis = e.axis)
           FROM decisions.learning_examples e JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = $1 ORDER BY e.axis, e.revision",
    )
    .bind(f.session)
    .fetch_all(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_lesson_kept_back_answers_the_live_question_until_it_proves_to_have_arrived()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let request = f.requests[0];
    let step = json!({ "asks": "step" });
    let (at_a_step, _) = hold(&f.handle, request, (HELD, step.clone())).await?;
    let (at_a_prompt, lesson) = hold(&f.handle, request, (HELD, json!({}))).await?;
    let (one_sided, _) = hold(&f.handle, request, (HELD, step)).await?;
    read_as(&f.handle, at_a_step, (true, true)).await?;
    read_as(&f.handle, at_a_prompt, (false, true)).await?;
    read_as(&f.handle, one_sided, (true, false)).await?;
    sqlx::query(
        r#"UPDATE decisions.lesson_candidate_receipts
              SET evidence = jsonb_build_object('moment_came', item_id = $2, 'names_seen', false)
            WHERE item_id IN ($1, $2)"#,
    )
    .bind(at_a_prompt)
    .bind(at_a_step)
    .execute(f.handle.pool())
    .await?;
    bash(&f, request, "ls").await?;

    sync_lesson_step_examples(&f.handle).await?;
    let of = |axis: &str, source: &str, target: &str, incumbent: Option<&str>, withdrawn| {
        let incumbent = incumbent.map(str::to_owned);
        let (axis, source) = (axis.to_owned(), source.to_owned());
        (axis, source, target.to_owned(), incumbent, withdrawn, true)
    };
    let situation = |gone| {
        of(
            "situation_*",
            "lesson_situation_kept_back",
            "false",
            None,
            gone,
        )
    };
    let wrong_hold = of(
        "step_*",
        "lesson_step_kept_back",
        "true",
        Some("false"),
        false,
    );
    let about = |gone| {
        let said = Some("false");
        of("lesson_*", "lesson_about_kept_back", "false", said, gone)
    };
    assert_eq!(
        from_holds(&f).await?,
        [about(false), situation(false), wrong_hold.clone()]
    );

    sqlx::query(
        "INSERT INTO memory.supplied_items (session_id, request_id, item_kind, lesson_id, route, item_text)
         SELECT session_id, id, 'lesson', $2, 'tether', $3 FROM requests.requests WHERE id = $1",
    )
    .bind(request)
    .bind(lesson)
    .bind(HELD)
    .execute(f.handle.pool())
    .await?;
    sync_lesson_step_examples(&f.handle).await?;
    assert_eq!(
        from_holds(&f).await?,
        [
            about(false),
            about(true),
            situation(false),
            situation(true),
            wrong_hold
        ]
    );
    Ok(())
}
