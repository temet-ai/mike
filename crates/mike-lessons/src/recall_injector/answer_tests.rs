use super::*;

fn row(id: i64, topic: Option<&str>) -> LessonRow {
    LessonRow {
        id,
        project_id: None,
        project_path: None,
        kind: "rule".to_owned(),
        text: "text".to_owned(),
        agent_id: None,
        stage: "live".to_owned(),
        source_turn_id: None,
        created_at: chrono::Utc::now(),
        expires_at: None,
        topic: topic.map(str::to_owned),
    }
}

fn topics(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn unmatched_typed_topics_without_a_row_are_returned_in_order() {
    let rows = vec![row(1, Some("deploy")), row(2, None)];
    let missing = unmatched(&topics(&["zzz", "deploy", "aaa"]), &rows);
    assert_eq!(missing, topics(&["zzz", "aaa"]));
}

#[test]
fn unmatched_with_no_rows_returns_every_typed_topic() {
    let missing = unmatched(&topics(&["deploy", "zzz"]), &[]);
    assert_eq!(missing, topics(&["deploy", "zzz"]));
}

fn offline() -> anyhow::Result<PersistHandle> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://127.0.0.1:1/answer_recall_offline")?;
    Ok(PersistHandle::from_pools(
        crate::store::persistence::pool_classes::PoolClasses::single(pool),
    ))
}

#[tokio::test]
async fn read_topics_with_a_remembered_mapping_include_the_mapped_topic() -> anyhow::Result<()> {
    let persist = offline()?;
    recall_topics::remember(&persist, 1, "deploy", "deploying-the-proxy");
    let read = recall_topics::expand(&persist, 1, &topics(&["deploy", "other"]));
    assert_eq!(read, topics(&["deploy", "other", "deploying-the-proxy"]));
    Ok(())
}

#[tokio::test]
async fn read_topics_without_a_remembered_mapping_are_the_typed_topics() -> anyhow::Result<()> {
    let persist = offline()?;
    let read = recall_topics::expand(&persist, 1, &topics(&["deploy"]));
    assert_eq!(read, topics(&["deploy"]));
    Ok(())
}

#[tokio::test]
async fn unasked_topics_after_mark_asked_leave_out_the_marked_ones() -> anyhow::Result<()> {
    let persist = offline()?;
    recall_topics::mark_asked(&persist, 1, &topics(&["zzz"]));
    let left = recall_topics::unasked(&persist, 1, &topics(&["zzz", "new"]));
    assert_eq!(left, topics(&["new"]));
    Ok(())
}
