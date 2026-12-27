use serde_json::{Value, json};

use super::sync_supply_verdict_examples;
use crate::store::persistence::supplied_items::tests::Fixture;

const SETTLED: &str = r#"
WITH of_turn AS (
    SELECT array_agg(ot.id ORDER BY ot.id) AS ids
      FROM memory.operator_turns ot JOIN requests.requests r ON r.id = ot.start_request_id
     WHERE r.id = ANY($1::bigint[])
), window_of AS (
    UPDATE memory.turn_facts f
       SET reply_window_segment_ids = ARRAY[t.ids[2]], next_genuine_request_id = $1[3],
           next_state = 'resolved'
      FROM of_turn t WHERE f.operator_turn_id = t.ids[1]
), call AS (
    INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
    SELECT 'toolu_' || gen_random_uuid(), r.id, 0, 'Bash', '{"command": "make check"}'::jsonb, r.session_id
      FROM requests.requests r WHERE r.id = $1[1]
    RETURNING id
), item AS (
    INSERT INTO memory.supplied_items (session_id, request_id, item_kind, lesson_id, route, item_text)
    SELECT r.session_id, r.id, 'lesson', l.id, 'proxy', replace(l.text, ' ', E'\n  ')
      FROM requests.requests r JOIN memory.lessons l ON l.id = $2 WHERE r.id = $1[1]
    RETURNING id, session_id
), receipt AS (
    INSERT INTO decisions.lesson_receipts
           (supplied_item_id, revision, verdict, available_at, writer, source, source_key, exposed_at,
            applicable, both_ways)
    SELECT i.id, 1, 'used', now(), 'session', 'lesson_action_v1', 'tool:' || c.id, now(), true, true
      FROM item i CROSS JOIN call c
)
INSERT INTO decisions.records
       (point, mode, question_set, question_set_hash, model_requested, state, questions, request_body,
        outcome, answers, composed, session_id)
SELECT 'supply_verdict', 'on', 'supply_verdict_v6', 'h', 'm',
       '{"memory": {"text": "Run the narrow test first"}, "supplied_turn_tool_calls": ["Bash make check"]}',
       '{}', '{}', 'ok', '{"situation_met": {"type": "noul", "noul": 0.9}}',
       jsonb_build_object('verdict', jsonb_build_object('item_id', i.id)), i.session_id
  FROM item i
RETURNING (SELECT jsonb_build_object('turns', ids) FROM of_turn)
          || jsonb_build_object('call', (SELECT id FROM call))"#;

type Kept = (String, Option<String>, bool, Value, bool, Option<Value>);

async fn settled(f: &Fixture) -> anyhow::Result<Value> {
    Ok(sqlx::query_scalar(SETTLED)
        .bind(&f.requests)
        .bind(f.lessons[0])
        .fetch_one(f.handle.pool())
        .await?)
}

async fn kept(f: &Fixture) -> anyhow::Result<Vec<Kept>> {
    Ok(sqlx::query_as(
        "SELECT e.axis, e.incumbent, e.withdrawn,
                (SELECT coalesce(jsonb_object_agg(o.kind || ':' || o.id, o.digest IS NOT NULL), '{}')
                   FROM jsonb_to_recordset(e.origins) AS o (kind text, id text, digest text)),
                decisions.learning_example_stands(e.id), t.ask
           FROM decisions.learning_examples e
           JOIN sessions.sessions s ON s.id = e.session_id
           LEFT JOIN decisions.learning_texts t ON t.example_id = e.id
          WHERE s.session_uuid = $1
          ORDER BY e.axis, e.revision",
    )
    .bind(f.session)
    .fetch_all(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn sync_names_every_row_and_takes_an_example_back_once_its_lesson_says_something_else()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let made = settled(&f).await?;

    sync_supply_verdict_examples(&f.handle).await?;

    let mut origins = json!({
        format!("lesson:{}", f.lessons[0]): true,
        format!("request:{}", f.requests[0]): true,
        format!("request:{}", f.requests[2]): true,
        format!("tool_use:{}", made["call"]): true,
    });
    let turns = made["turns"].as_array().into_iter().flatten();
    for (at, turn) in turns.enumerate() {
        origins[format!("turn:{turn}")] = json!(true);
        if at < 2 {
            origins[format!("turn_answer:{turn}")] = json!(true);
        }
    }
    let first = kept(&f).await?;
    let axes: Vec<_> = first
        .iter()
        .map(|(axis, said, withdrawn, _, stands, _)| {
            (axis.as_str(), said.as_deref(), *withdrawn, *stands)
        })
        .collect();
    assert_eq!(
        axes,
        [
            ("acted_on_memory", None, false, true),
            ("situation_met", Some("true"), false, true),
        ]
    );
    for (axis, _, _, named, _, ask) in &first {
        assert_eq!(named, &origins, "{axis}");
        let ask = ask.clone().unwrap_or_default();
        assert_eq!(ask["question_key"], json!(axis));
        assert_eq!(ask.get("origins"), None);
    }

    sqlx::query("UPDATE memory.lessons SET text = 'Run every test' WHERE id = $1")
        .bind(f.lessons[0])
        .execute(f.handle.pool())
        .await?;
    sync_supply_verdict_examples(&f.handle).await?;

    let after: Vec<_> = kept(&f)
        .await?
        .into_iter()
        .map(|(axis, _, withdrawn, _, _, ask)| (axis, withdrawn, ask.is_some()))
        .collect();
    let taken_back = |axis: &str| {
        [
            (axis.to_owned(), false, false),
            (axis.to_owned(), true, false),
        ]
    };
    assert_eq!(
        after,
        [taken_back("acted_on_memory"), taken_back("situation_met")].concat(),
        "the words it was made from are gone, and so is the text"
    );
    Ok(())
}

async fn acted_by(f: &Fixture) -> anyhow::Result<Vec<(String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (e.source) e.source, e.withdrawn
           FROM decisions.learning_examples e JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = $1 AND e.axis = 'acted_on_memory'
          ORDER BY e.source, e.revision DESC",
    )
    .bind(f.session)
    .fetch_all(f.handle.pool())
    .await?)
}

async fn could_go_either_way(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        r#"UPDATE decisions.lesson_receipts g SET revision = g.revision + 1, evidence = '{"acted": true}'
             FROM memory.supplied_items i JOIN sessions.sessions s ON s.id = i.session_id
            WHERE g.supplied_item_id = i.id AND s.session_uuid = $1"#,
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn sync_trains_on_a_new_family_and_never_on_one_that_was_held_out_before()
-> anyhow::Result<()> {
    let (new, held_out) = (Fixture::boot().await?, Fixture::boot().await?);
    settled(&new).await?;
    could_go_either_way(&new).await?;
    sync_supply_verdict_examples(&new.handle).await?;
    assert_eq!(
        acted_by(&new).await?,
        [("lesson_followed".to_owned(), false)]
    );

    settled(&held_out).await?;
    sync_supply_verdict_examples(&held_out.handle).await?;
    let only_a_test = [("lesson_action".to_owned(), false)];
    assert_eq!(acted_by(&held_out).await?, only_a_test);
    sqlx::query(
        "UPDATE decisions.lesson_receipt_sources SET installed_at = now() + interval '1 hour'",
    )
    .execute(held_out.handle.pool())
    .await?;
    could_go_either_way(&held_out).await?;
    sync_supply_verdict_examples(&held_out.handle).await?;
    assert_eq!(acted_by(&held_out).await?, only_a_test);
    new._db.cleanup().await?;
    held_out._db.cleanup().await
}
