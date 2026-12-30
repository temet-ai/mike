use std::collections::{BTreeMap, HashMap};
use std::future::Future;

use chrono::{Duration, Utc};
use metrics_exporter_prometheus::PrometheusBuilder;
use serde_json::{Value, json};

use super::example_store::withdraw_what_no_longer_stands;
use super::hydrate::{Rebuilder, install_rebuilders, text_of, texts_of};
use super::text_world::{AXIS, World, asked, erased, example, kept, saying};
use super::{
    NewExample, digest_of, made_from, origin_read, origin_there, upsert_examples, withdraw_examples,
};
use crate::metrics::names::HISTOGRAM_DB_QUERY_DURATION_MS;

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

fn two_cases_are_built_again() {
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
}

async fn with_its_reads<T>(work: impl Future<Output = T>) -> (T, Option<u64>) {
    let recorder = PrometheusBuilder::new().build_recorder();
    let handle = recorder.handle();
    let _guard = metrics::set_default_local_recorder(&recorder);
    let done = work.await;
    let counted = format!(
        "{HISTOGRAM_DB_QUERY_DURATION_MS}_count{{method=\"learning_text_of_example\",outcome=\"ok\"}} "
    );
    let reads = handle
        .render()
        .lines()
        .find_map(|line| line.strip_prefix(&counted)?.trim().parse().ok());
    (done, reads)
}

#[tokio::test]
async fn a_reference_is_built_again_and_must_be_the_same_text() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let state = json!({"text": "built again"});
    let questions = json!({AXIS: {}});
    two_cases_are_built_again();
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
    let restored = super::population::restored_questions(&world.persist, AXIS, &ids);
    let (headers, reads) = with_its_reads(restored).await;
    assert_eq!(reads, Some(1));
    assert_eq!(
        headers?,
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

const ITS_RECORDED_CALL: &str = "WITH call AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    VALUES (gen_random_uuid(), 'a_point', 'v1', $1, $1, 'eligible', now(), now())
    RETURNING id
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, 'right', 'right', $1, 0, 'yes_no' FROM call
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash) SELECT id, 'h' FROM call
), records AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions,
            request_body, outcome, answers)
    VALUES ('a_point', 'on', 'v1', 'h', 'local/test', '{\"text\": \"as it was asked\"}',
            '{\"right\": {}}', '{}', 'ok', '{}')
    RETURNING id
)
INSERT INTO decisions.attempts
       (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at, record_id)
SELECT gen_random_uuid(), call.id, 'active', 'fresh', 'answered', 'local/test', 'today', now(),
       records.id
  FROM call, records";

fn said(world: &World, item: &str, words: &str) -> NewExample {
    let session = world.sessions[0];
    let mut one = example(item, session, Utc::now());
    one.ask = saying(words, vec![origin_there("session", session)]);
    one
}

async fn every_revision(world: &World) -> anyhow::Result<BTreeMap<String, i64>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT item_key || '/' || revision, id FROM decisions.learning_examples ORDER BY id",
    )
    .fetch_all(world.persist.pool())
    .await?;
    Ok(rows.into_iter().collect())
}

async fn of_every_kind(world: &World) -> anyhow::Result<BTreeMap<String, i64>> {
    let mut from_digest = example("case:1", world.sessions[0], Utc::now());
    let digest = digest_of(&json!({"text": "built again"}), &json!({AXIS: {}}));
    from_digest.ask = Some(made_from(
        json!({"digest": digest}),
        [origin_there("session", world.sessions[0])],
    ));
    let gone = said(world, "gone", "taken back");
    let given = [
        said(world, "kept", "kept words"),
        said(world, "changed", "first words"),
        gone.clone(),
        example("recorded", world.sessions[0], Utc::now()),
        from_digest,
    ];
    upsert_examples(&world.persist, &given).await?;
    upsert_examples(&world.persist, &[said(world, "changed", "other words")]).await?;
    withdraw_examples(&world.persist, &[gone.key()]).await?;
    sqlx::query(ITS_RECORDED_CALL)
        .bind("recorded")
        .execute(world.persist.pool())
        .await?;
    every_revision(world).await
}

#[tokio::test]
async fn several_texts_are_read_at_once_and_each_is_the_one_it_gives_alone() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    two_cases_are_built_again();
    let known = of_every_kind(&world).await?;
    assert_eq!(known.len(), 7);
    let ids: Vec<i64> = known.values().copied().chain([i64::MAX]).collect();

    for whole_call in [false, true] {
        let (texts, reads) = with_its_reads(texts_of(&world.persist, &ids, whole_call)).await;
        assert_eq!(reads, Some(1));
        let texts: HashMap<i64, Value> = texts?;
        let words: BTreeMap<&str, &Value> = known
            .iter()
            .filter_map(|(name, id)| Some((name.as_str(), &texts.get(id)?["state"]["text"])))
            .collect();
        assert_eq!(
            json!(words),
            json!({"kept/1": "kept words", "changed/2": "other words",
                   "recorded/1": "as it was asked", "case:1/1": "built again"})
        );
        for id in &ids {
            let alone = text_of(&world.persist, *id, whole_call).await?;
            assert_eq!(alone.as_ref(), texts.get(id), "{id}");
        }
    }

    let many: Vec<NewExample> = (0..101)
        .map(|n| said(&world, &format!("many:{n}"), "one of many"))
        .collect();
    upsert_examples(&world.persist, &many).await?;
    let known = every_revision(&world).await?;
    let many = known.iter().filter(|(name, _)| name.starts_with("many:"));
    let ids: Vec<i64> = many.map(|(_, id)| *id).collect();
    let (texts, reads) = with_its_reads(texts_of(&world.persist, &ids, false)).await;
    assert_eq!((texts?.len(), reads), (101, Some(2)));
    world.close().await
}

#[tokio::test]
async fn a_write_erases_the_text_it_replaces_and_any_that_expired() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let given = ["due", "stays", "changes"].map(|item| said(&world, item, item));
    upsert_examples(&world.persist, &given).await?;
    sqlx::query(
        "UPDATE decisions.learning_texts t SET expires_at = now()
           FROM decisions.learning_examples e WHERE e.id = t.example_id AND e.item_key = 'due'",
    )
    .execute(world.persist.pool())
    .await?;

    upsert_examples(&world.persist, &[said(&world, "changes", "changed")]).await?;
    assert_eq!(
        world.texts().await?,
        [
            erased("expired"),
            kept("stays"),
            erased("replaced"),
            kept("changed")
        ]
    );
    world.close().await
}

const THE_ERASE_MIGRATION: &str = include_str!(
    "../../../store/persistence/migrations/20270101020281_erase_texts_of_earlier_revisions.sql"
);

const WITHDRAWN_WITHOUT_AN_ERASE: &str = "INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
            target, origins, writer, source, source_version, source_key, revision, withdrawn)
    SELECT point, variant, axis, item_key, group_key, session_id, decided_at, available_at, '{}',
           target, origins, writer, source, source_version, source_key, revision + 1, true
      FROM decisions.learning_examples WHERE item_key = $1";

#[tokio::test]
async fn a_withdrawal_from_before_the_trigger_is_erased_when_the_trigger_comes()
-> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let pool = world.persist.pool();
    sqlx::query(
        "DROP TRIGGER trg_learning_examples_erase_earlier_texts ON decisions.learning_examples",
    )
    .execute(pool)
    .await?;
    let given = ["gone", "stays"].map(|item| said(&world, item, item));
    upsert_examples(&world.persist, &given).await?;
    sqlx::query(WITHDRAWN_WITHOUT_AN_ERASE)
        .bind("gone")
        .execute(pool)
        .await?;
    assert_eq!(world.texts().await?, [kept("gone"), kept("stays")]);

    let mut tx = pool.begin().await?;
    sqlx::raw_sql(THE_ERASE_MIGRATION).execute(&mut *tx).await?;
    tx.commit().await?;
    upsert_examples(&world.persist, &[said(&world, "another", "another")]).await?;
    assert_eq!(
        world.texts().await?,
        [erased("withdrawn"), kept("stays"), kept("another")]
    );
    world.close().await
}
