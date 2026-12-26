use serde_json::{Value, json};

use super::outcome_sync_support_tests::{Env, NewRecord, pair};

const SEARCH_SOURCE: &str = "search_result_opened";

fn noul(p: f64) -> Value {
    json!({"type": "noul", "noul": p})
}

fn grade_record(event_id: Option<i64>, answers: Value) -> NewRecord<'static> {
    let mut verdict = json!({"score": 0.8});
    if let (Some(id), Some(fields)) = (event_id, verdict.as_object_mut()) {
        fields.insert("search_event_id".to_owned(), json!(id));
    }
    let mut record = NewRecord::new("search_grade", "labelled");
    record.composed = json!({"error": null, "answers": answers, "verdict": verdict});
    record
}

async fn search_event(
    env: &Env,
    query: &str,
    references: &[&str],
    used: &[&str],
    final_used: bool,
) -> anyhow::Result<i64> {
    let returned: Vec<Value> = references
        .iter()
        .map(|r| json!({"reference": r, "score": 0.5}))
        .collect();
    let used: Vec<String> = used.iter().map(|u| (*u).to_owned()).collect();
    Ok(sqlx::query_scalar::<_, i64>(
        "INSERT INTO memory.search_events
             (session_id, tool, query, returned, rerank_state, used_references, used_final_at)
         VALUES ($1, 'search_project_knowledge', $2, $3, 'reranked', $4,
                 CASE WHEN $5 THEN now() ELSE NULL END)
         RETURNING id",
    )
    .bind(env.session_id)
    .bind(query)
    .bind(Value::Array(returned))
    .bind(used)
    .bind(final_used)
    .fetch_one(env.handle.pool())
    .await?)
}

#[tokio::test]
async fn search_grade_is_right_when_a_relevant_result_was_cited_and_wrong_when_an_irrelevant_one_was()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let tag = uuid::Uuid::new_v4();
    let cited_relevant =
        search_event(&env, &format!("a {tag}"), &["a1", "a2"], &["a1"], true).await?;
    let cited_irrelevant =
        search_event(&env, &format!("b {tag}"), &["b1", "b2"], &["b2"], true).await?;
    let still_open = search_event(&env, &format!("c {tag}"), &["c1"], &["c1"], false).await?;
    let answers = json!({"result_1": noul(0.9), "result_2": noul(0.1)});
    let wrong_answers = json!({"result_1": noul(0.9), "result_2": noul(0.2)});
    let right = env
        .record(grade_record(Some(cited_relevant), answers))
        .await?;
    let wrong = env
        .record(grade_record(Some(cited_irrelevant), wrong_answers))
        .await?;
    let open = env
        .record(grade_record(
            Some(still_open),
            json!({"result_1": noul(0.9)}),
        ))
        .await?;
    assert_eq!(env.sync().await?, 2);
    assert_eq!(env.labels(right).await?, vec![pair("right", SEARCH_SOURCE)]);
    assert_eq!(env.labels(wrong).await?, vec![pair("wrong", SEARCH_SOURCE)]);
    assert!(env.labels(open).await?.is_empty());
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

#[tokio::test]
async fn search_grade_without_an_event_id_finds_the_event_by_its_query() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let query = format!("a query {}", uuid::Uuid::new_v4());
    search_event(&env, &query, &["x1", "x2"], &["x1"], true).await?;
    let record = env
        .record(grade_record(
            None,
            json!({"result_1": noul(0.9), "result_2": noul(0.2)}),
        ))
        .await?;
    sqlx::query("UPDATE decisions.records SET state = $2 WHERE id = $1")
        .bind(record)
        .bind(json!({"query": query}))
        .execute(env.handle.pool())
        .await?;
    assert_eq!(env.sync().await?, 1);
    assert_eq!(
        env.labels(record).await?,
        vec![pair("right", SEARCH_SOURCE)]
    );
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

#[tokio::test]
async fn search_grade_says_nothing_when_no_result_was_used() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let query = format!("unused {}", uuid::Uuid::new_v4());
    let unused = search_event(&env, &query, &["x1", "x2"], &[], true).await?;
    let all_irrelevant = env
        .record(grade_record(
            Some(unused),
            json!({"result_1": noul(0.1), "result_2": noul(0.2)}),
        ))
        .await?;
    assert_eq!(env.sync().await?, 0);
    assert!(env.labels(all_irrelevant).await?.is_empty());
    env.finish().await
}

#[tokio::test]
async fn labels_of_the_old_search_source_stay_stored_and_are_not_read() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let record = env
        .record(grade_record(None, json!({"result_1": noul(0.1)})))
        .await?;
    sqlx::query(
        "INSERT INTO decisions.outcomes (record_id, label, label_source, evidence, writer)
         VALUES ($1, 'right', 'search_result_used', '{}'::jsonb, 'session')",
    )
    .bind(record)
    .execute(env.handle.pool())
    .await?;
    let (stored, read): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM decisions.outcomes WHERE record_id = $1 AND writer = 'session'),
                (SELECT count(*) FROM decisions.labels WHERE record_id = $1)",
    )
    .bind(record)
    .fetch_one(env.handle.pool())
    .await?;
    assert_eq!((stored, read), (1, 0));
    env.finish().await
}
