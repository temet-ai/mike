use chrono::{Duration, Utc};
use serde_json::json;

use super::example_store::withdraw_what_no_longer_stands;
use super::hydrate::{Rebuilder, install_rebuilders, text_of};
use super::text_world::{AXIS, World, asked, erased, example, kept, saying};
use super::{digest_of, made_from, origin_read, origin_there, upsert_examples, withdraw_examples};

#[tokio::test]
async fn a_text_goes_when_its_example_is_replaced_withdrawn_or_old() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let (_, mail) = world.message("hello").await?;
    let mut one = example("case:1", world.sessions[0], now);
    let origins = || vec![origin_read("message", &mail, "hello")];
    one.ask = Some(json!({"state": {}, "questions": {}}));
    assert!(
        upsert_examples(&world.persist, &[one.clone()])
            .await
            .is_err()
    );

    one.ask = saying("first words", origins());
    upsert_examples(&world.persist, &[one.clone()]).await?;
    assert_eq!(
        upsert_examples(&world.persist, &[one.clone()])
            .await?
            .unchanged,
        1
    );
    assert_eq!(world.texts().await?, [kept("first words")]);
    one.ask = saying("other words", origins());
    assert_eq!(
        upsert_examples(&world.persist, &[one.clone()])
            .await?
            .revised,
        1
    );
    assert_eq!(
        world.texts().await?,
        [erased("replaced"), kept("other words")]
    );
    withdraw_examples(&world.persist, &[one.key()]).await?;
    assert_eq!(
        world.texts().await?,
        [erased("replaced"), erased("withdrawn")]
    );

    let mut old = example("case:2", world.sessions[0], now - Duration::days(61));
    old.ask = saying("old words", origins());
    upsert_examples(&world.persist, &[old]).await?;
    assert_eq!(world.texts().await?.len(), 2, "too old to be kept at all");
    one.ask = saying("words again", origins());
    upsert_examples(&world.persist, &[one]).await?;
    sqlx::query("UPDATE decisions.learning_texts SET expires_at = now() WHERE ask IS NOT NULL")
        .execute(world.persist.pool())
        .await?;
    withdraw_what_no_longer_stands(&world.persist, &asked()).await?;
    assert_eq!(world.texts().await?.last(), Some(&erased("expired")));
    assert_eq!(world.ids().await?.len(), 2, "the examples themselves stay");
    world.close().await
}

#[tokio::test]
async fn a_text_that_changed_while_its_batch_waited_is_refused() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let (id, mail) = world.message("hello").await?;
    let mut waiting = example("case:1", world.sessions[2], Utc::now());
    waiting.ask = saying("hello", vec![origin_read("message", &mail, "hello")]);
    let gone = Some(made_from(
        json!({"state": {}, "questions": {}}),
        [json!({"kind": "message", "id": mail, "digest": null})],
    ));

    sqlx::query("UPDATE mailbox.messages SET body = 'corrected' WHERE id = $1")
        .bind(id)
        .execute(world.persist.pool())
        .await?;

    let stale = upsert_examples(&world.persist, &[waiting.clone()]).await?;
    assert_eq!((stale.added, stale.refused), (0, 1));
    waiting.ask = gone;
    assert_eq!(
        upsert_examples(&world.persist, &[waiting.clone()])
            .await?
            .refused,
        1
    );
    assert!(world.texts().await?.is_empty() && world.ids().await?.is_empty());
    waiting.ask = saying(
        "corrected",
        vec![origin_read("message", &mail, "corrected")],
    );
    assert_eq!(upsert_examples(&world.persist, &[waiting]).await?.added, 1);
    world.close().await
}

#[tokio::test]
async fn a_reference_is_built_again_and_must_be_the_same_text() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let state = json!({"text": "built again"});
    let questions = json!({AXIS: {}});
    install_rebuilders(vec![Rebuilder {
        source: "receipt",
        source_version: 1,
        rebuild: |_, key| {
            let known = key == "case:1" || key == "case:2";
            Box::pin(async move {
                Ok(known
                    .then(|| json!({"state": {"text": "built again"}, "questions": {AXIS: {}}})))
            })
        },
    }]);
    let session = world.sessions[0];
    let given = |item: &str, digest: String| {
        let mut one = example(item, session, Utc::now());
        one.ask = Some(made_from(
            json!({"digest": digest}),
            [origin_there("session", session)],
        ));
        one
    };
    let same = given("case:1", digest_of(&state, &questions));
    let changed = given("case:2", digest_of(&json!({"text": "before"}), &questions));
    let unknown = given("case:3", digest_of(&state, &questions));
    upsert_examples(&world.persist, &[same, changed, unknown]).await?;
    assert!(world.texts().await?.is_empty());

    let ids = world.ids().await?;
    let headers = super::population::restored_questions(&world.persist, AXIS, &ids).await?;
    assert_eq!(
        headers,
        json!({(ids[0].to_string()): {
            "question_key": AXIS, "questions": questions
        }})
    );
    let found = text_of(&world.persist, ids[0], false).await?;
    assert_eq!(found.map(|text| text["state"].clone()), Some(state));
    assert_eq!(text_of(&world.persist, ids[1], false).await?, None);
    assert_eq!(text_of(&world.persist, ids[2], false).await?, None);
    world.close().await
}

const REPLAYED: &str = "INSERT INTO decisions.learning_replays (example_id, model, answer, answers)
     SELECT id, 'today', 'a-thread-name', '{\"which\": {\"type\": \"choice\", \"choice\": \"a-thread-name\"}}'
       FROM decisions.learning_examples WHERE NOT withdrawn
     ON CONFLICT DO NOTHING";

async fn replays(world: &World) -> anyhow::Result<Vec<(bool, bool, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT answer IS NOT NULL, answers IS NOT NULL, error
           FROM decisions.learning_replays ORDER BY example_id",
    )
    .fetch_all(world.persist.pool())
    .await?)
}

#[tokio::test]
async fn what_a_replay_said_goes_with_its_example() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let old = example("old", world.sessions[0], now - Duration::days(61));
    let mut kept = example("kept", world.sessions[0], now);
    let gone = example("gone", world.sessions[0], now);
    upsert_examples(&world.persist, &[old, kept.clone(), gone.clone()]).await?;
    sqlx::query(REPLAYED).execute(world.persist.pool()).await?;

    withdraw_examples(&world.persist, &[gone.key()]).await?;
    let withdrawn = (false, false, Some("withdrawn".to_owned()));
    assert_eq!(
        replays(&world).await?,
        [(true, false, None), (true, true, None), withdrawn.clone()]
    );

    kept.target = "false".to_owned();
    upsert_examples(&world.persist, &[kept]).await?;
    assert_eq!(
        replays(&world).await?,
        [(true, false, None), (true, false, None), withdrawn]
    );
    world.close().await
}
