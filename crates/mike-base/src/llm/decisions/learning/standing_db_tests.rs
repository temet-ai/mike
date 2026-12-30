use chrono::{Duration, Utc};
use serde_json::json;

use super::cycle::{Step, put_in_force_by_hand};
use super::example_store::withdraw_what_no_longer_stands;
use super::hydrate::text_of;
use super::made_up_cases::yes_no;
use super::run_store::in_force;
use super::text_world::{POINT, World, asked, erased, example, kept, saying};
use super::{
    NewExample, SyncScope, made_from, origin_read, origin_there, upsert_examples, withdraw_examples,
};
use crate::llm::decisions::store;
use crate::store::persistence::test_support::TestDb;

#[tokio::test]
async fn a_key_names_a_row_only_with_an_id_of_the_right_shape() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let (here, now) = (world.sessions[0], Utc::now());
    let named = [
        example("search:session:0b7e2f3a-1c4d", here, now),
        example("message:77", here, now),
        example(&format!("session:{here}/search:2"), here, now),
        example("lesson:999/rev:1", here, now),
    ];
    let synced = upsert_examples(&world.persist, &named).await?;
    assert_eq!(
        (synced.added, synced.refused),
        (3, 1),
        "there is no lesson 999"
    );
    world.close().await
}

const TWO_TURNS_AND_A_REQUEST_WITHOUT_ONE: &str = "WITH asked AS (
    INSERT INTO requests.requests
           (session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
            status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id)
    SELECT $1, s.project_id, m.id, '/v1/messages', false, 0, false, st.id, '{}', '', '', t.id, o.id
      FROM sessions.sessions s, requests.methods m, requests.statuses st, requests.turn_types t,
           requests.turn_origins o, generate_series(1, 3)
     WHERE s.id = $1 AND m.code = 'POST' AND st.code = 'complete' AND t.code = 'user_prompt'
       AND o.code = 'primary'
    RETURNING id, project_id
), used AS (
    INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, session_id)
    SELECT 'use_' || id, id, 0, 'Bash', $1 FROM asked
)
SELECT id FROM asked ORDER BY id";

const THEIR_TURNS: &str = "WITH turns AS (
    INSERT INTO memory.operator_turns
           (session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt)
    SELECT session_id, project_id, id, id, 'operator', 'do ' || id
      FROM requests.requests WHERE id = ANY($1)
    RETURNING id, start_request_id
), named AS (
    UPDATE requests.requests r SET operator_turn_id = t.id
      FROM turns t WHERE t.start_request_id = r.id
)
SELECT id FROM turns ORDER BY start_request_id";

const ORIGINS_READ_DIFFERENTLY: &str = concat!(
    "WITH origins_named AS MATERIALIZED (
         SELECT kind, id FROM unnest($1::text[]) AS kind, unnest($2::text[]) AS id
     ),",
    include_str!("sql/origins_now.sql"),
    "SELECT n.kind || ':' || n.id
       FROM origins_named n
       LEFT JOIN origins_now now ON now.kind = n.kind AND now.id = n.id
      WHERE now.digest IS DISTINCT FROM decisions.learning_origin_now(n.kind, n.id)
      ORDER BY 1"
);

const KINDS: [&str; 15] = [
    "turn",
    "turn_answer",
    "judged_turn",
    "session",
    "request",
    "tool_use",
    "message",
    "project",
    "lesson",
    "thread",
    "thread_log",
    "thread_state",
    "blind_check",
    "session_note",
    "unheard_of",
];

async fn origins_read_differently(world: &World, ids: &[&[i64]]) -> anyhow::Result<Vec<String>> {
    let kinds: Vec<String> = KINDS.iter().map(ToString::to_string).collect();
    let mut ids: Vec<String> = ids.concat().iter().map(ToString::to_string).collect();
    ids.extend(["0", "", "abc", "5@6"].map(str::to_owned));
    Ok(sqlx::query_scalar(ORIGINS_READ_DIFFERENTLY)
        .bind(kinds)
        .bind(ids)
        .fetch_all(world.persist.pool())
        .await?)
}

#[tokio::test]
async fn a_left_out_turn_takes_its_requests_and_tool_calls_along() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let session = world.sessions[0];
    let pool = world.persist.pool();
    let requests: Vec<i64> = sqlx::query_scalar(TWO_TURNS_AND_A_REQUEST_WITHOUT_ONE)
        .bind(session)
        .fetch_all(pool)
        .await?;
    sqlx::query("UPDATE requests.requests SET operator_turn_id = NULL WHERE id = ANY($1)")
        .bind(&requests)
        .execute(pool)
        .await?;
    let turns: Vec<i64> = sqlx::query_scalar(THEIR_TURNS)
        .bind(&requests[..2])
        .fetch_all(pool)
        .await?;
    let calls: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM tools.uses WHERE session_id = $1 ORDER BY request_id")
            .bind(session)
            .fetch_all(pool)
            .await?;
    let origins = [("request", &requests), ("tool_use", &calls)];
    let named: Vec<NewExample> = origins
        .iter()
        .flat_map(|(kind, ids)| ids.iter().map(move |id| (*kind, *id)))
        .map(|(kind, id)| NewExample {
            ask: Some(made_from(json!({}), [origin_there(kind, id)])),
            source_key: format!("turn:{}", turns[1]),
            ..example(&format!("case:{kind}:{id}"), session, Utc::now())
        })
        .collect();
    assert_eq!(upsert_examples(&world.persist, &named).await?.added, 6);
    let ids: [&[i64]; 4] = [&requests, &calls, &turns, &world.sessions];
    assert!(origins_read_differently(&world, &ids).await?.is_empty());

    sqlx::query(
        "INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, $2, 'probe_prompt', id FROM eval.import_batches",
    )
    .bind(session)
    .bind(turns[0])
    .execute(pool)
    .await?;

    assert!(origins_read_differently(&world, &ids).await?.is_empty());

    let gone = withdraw_what_no_longer_stands(&world.persist, &asked()).await?;
    assert_eq!(gone, 4, "the earlier turn's, and those that name no turn");
    let left: Vec<String> =
        sqlx::query_scalar("SELECT item_key FROM decisions.learning_evidence ORDER BY item_key")
            .fetch_all(pool)
            .await?;
    assert_eq!(
        left,
        [
            format!("case:request:{}", requests[1]),
            format!("case:tool_use:{}", calls[1])
        ]
    );
    assert_eq!(upsert_examples(&world.persist, &named).await?.refused, 4);
    world.close().await
}

async fn numbers_left(world: &World) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT item_key FROM decisions.learning_examples WHERE features <> '{}' ORDER BY id",
    )
    .fetch_all(world.persist.pool())
    .await?)
}

#[tokio::test]
async fn a_withdrawal_leaves_no_numbers_whichever_way_it_came() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let all: Vec<NewExample> = ["by_hand", "by_sync", "earlier", "stays"]
        .iter()
        .map(|item| example(item, world.sessions[0], now))
        .collect();
    let mut before = all.clone();
    for one in &mut before {
        one.target = "false".to_owned();
    }
    upsert_examples(&world.persist, &before).await?;
    upsert_examples(&world.persist, &all).await?;
    assert_eq!(numbers_left(&world).await?.len(), 8);

    withdraw_examples(&world.persist, &[all[0].key()]).await?;
    assert_eq!(numbers_left(&world).await?.len(), 6);
    let scope = SyncScope {
        point: POINT.to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        since: now - Duration::days(1),
    };
    let synced = store(&world.persist)
        .sync_learning_examples(&scope, &all[2..])
        .await?;
    assert_eq!(synced.withdrawn, 1);
    assert_eq!(
        numbers_left(&world).await?,
        ["earlier", "stays", "earlier", "stays"]
    );

    sqlx::query(
        "INSERT INTO decisions.learning_examples
                (point, variant, axis, item_key, group_key, decided_at, available_at, features,
                 target, writer, source, source_key, revision, withdrawn)
         SELECT point, variant, axis, item_key, group_key, decided_at, available_at, features,
                target, writer, source, source_key, 3, true
           FROM decisions.learning_examples WHERE item_key = 'earlier' AND revision = 2",
    )
    .execute(world.persist.pool())
    .await?;
    assert_eq!(numbers_left(&world).await?.len(), 5);
    assert_eq!(
        withdraw_what_no_longer_stands(&world.persist, &asked()).await?,
        1
    );
    assert_eq!(numbers_left(&world).await?, ["stays", "stays"]);
    assert_eq!(
        withdraw_what_no_longer_stands(&world.persist, &asked()).await?,
        0
    );
    world.close().await
}

#[tokio::test]
async fn a_changed_or_excluded_source_takes_its_examples_with_it() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let (first, mail) = world.message("hello").await?;
    let (_, other_mail) = world.message("goodbye").await?;
    let mut one = example("case:1", world.sessions[2], now - Duration::days(50));
    one.ask = saying("hello", vec![origin_read("message", mail, "hello")]);
    let mut two = example("case:2", world.sessions[2], now);
    two.ask = saying(
        "goodbye",
        vec![origin_read("message", other_mail, "goodbye")],
    );
    let both = [one, two];
    upsert_examples(&world.persist, &both).await?;
    let ids = world.ids().await?;
    assert!(text_of(&world.persist, ids[0], false).await?.is_some());

    sqlx::query("UPDATE mailbox.messages SET body = 'taken back' WHERE id = $1")
        .bind(first)
        .execute(world.persist.pool())
        .await?;
    assert_eq!(text_of(&world.persist, ids[0], false).await?, None);
    assert_eq!(
        withdraw_what_no_longer_stands(&world.persist, &asked()).await?,
        1
    );
    assert_eq!(world.texts().await?, [erased("withdrawn"), kept("goodbye")]);
    assert_eq!(world.ids().await?, ids[1..]);

    world.exclude(world.sessions[1]).await?;
    assert_eq!(text_of(&world.persist, ids[1], false).await?, None);
    assert_eq!(
        withdraw_what_no_longer_stands(&world.persist, &asked()).await?,
        1
    );
    assert_eq!(
        world.texts().await?,
        [erased("withdrawn"), erased("withdrawn")]
    );
    assert!(numbers_left(&world).await?.is_empty());
    assert_eq!(upsert_examples(&world.persist, &both).await?.refused, 2);
    assert!(world.ids().await?.is_empty());

    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now()")
        .execute(world.persist.pool())
        .await?;
    let again = upsert_examples(&world.persist, &both).await?;
    assert_eq!((again.revised, again.refused), (1, 1));
    assert_eq!(world.ids().await?.len(), 1, "the changed text stays out");
    world.close().await
}

#[tokio::test]
async fn a_model_goes_when_a_session_it_learned_from_is_excluded() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let examples: Vec<NewExample> = yes_no(600, 0.6)
        .into_iter()
        .map(|row| NewExample {
            session_id: (row.id < 100 && row.id % 5 == 0).then_some(world.sessions[1]),
            features: row.features,
            target: row.target,
            incumbent: row.incumbent,
            available_at: row.known_at,
            ..example(&row.item_key, world.sessions[1], row.decided_at)
        })
        .collect();
    upsert_examples(&world.persist, &examples).await?;
    let (step, reason) = world.learn().await?;
    assert_eq!(step, Step::Activated, "{reason}");
    let fitted: Option<i64> =
        sqlx::query_scalar("SELECT max(artifact_id) FROM decisions.learning_runs")
            .fetch_one(world.persist.pool())
            .await?;
    let before = in_force(&world.persist, &asked()).await?;
    let before = before.ok_or_else(|| anyhow::anyhow!("nothing in force"))?;

    world.exclude(world.sessions[1]).await?;
    world.learn().await?;

    let excluded: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM decisions.learning_examples WHERE session_id = $1")
            .bind(world.sessions[1])
            .fetch_all(world.persist.pool())
            .await?;
    assert!(before.learned_from.iter().any(|id| excluded.contains(id)));
    let after = in_force(&world.persist, &asked()).await?;
    let after = after.ok_or_else(|| anyhow::anyhow!("no new fit took its place"))?;
    assert_ne!(after.artifact_id, before.artifact_id);
    assert!(!after.learned_from.iter().any(|id| excluded.contains(id)));
    assert!(!put_in_force_by_hand(&world.persist, &asked(), fitted, "again").await?);
    world.close().await
}

#[tokio::test]
async fn the_functions_called_for_each_row_keep_their_plans() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let functions = [
        "decisions.is_typed_by_the_operator(bigint)",
        "decisions.learning_call(text, text, text, text, timestamptz, boolean)",
        "decisions.learning_example_stands(bigint)",
    ];
    let without: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM unnest($1::text[]) AS name
           JOIN pg_proc p ON p.oid = name::regprocedure
          WHERE NOT coalesce('plan_cache_mode=auto' = ANY(p.proconfig), false)",
    )
    .bind(functions.map(str::to_owned).to_vec())
    .fetch_all(persist.pool())
    .await?;
    assert!(
        without.is_empty(),
        "CREATE OR REPLACE FUNCTION dropped SET plan_cache_mode = 'auto' of {without:?}"
    );
    persist.pool().close().await;
    db.cleanup().await
}
