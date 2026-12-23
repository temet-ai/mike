use serde::Serialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::WorkThreadError;
use super::lock::{LockedThread, NewLogEntry, Tx, insert_log};
use super::meta::{MetaUpdate, apply_meta};
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, Default)]
pub struct Writer<'a> {
    pub session_uuid: Option<Uuid>,
    pub commit_sha: Option<&'a str>,
}

#[derive(Debug, Serialize)]
struct MetaValues {
    title: Option<String>,
    goal: Option<String>,
    status: Option<String>,
    branch: Option<String>,
    worktree: Option<String>,
    depends_on: Vec<String>,
    acceptance_criteria: Option<String>,
}

pub async fn replace_meta(
    tx: &mut Tx<'_>,
    project_id: i64,
    thread: &LockedThread,
    thread_slug: &str,
    meta: &MetaUpdate<'_>,
    writer: Writer<'_>,
) -> Result<(), WorkThreadError> {
    let before = current_meta(tx, thread.id).await?;
    apply_meta(tx, project_id, thread, thread_slug, meta).await?;
    let replaced = replaced(before, &current_meta(tx, thread.id).await?);
    if replaced.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = replaced.keys().map(String::as_str).collect();
    let summary = format!("Replaced: {}", names.join(", "));
    let body = replaced_text(&replaced);
    insert_log(
        tx,
        NewLogEntry {
            thread_id: thread.id,
            kind: "state-replaced",
            session_uuid: writer.session_uuid,
            commit_sha: writer.commit_sha,
            summary: &summary,
            body: &body,
            data: Some(&Value::Object(replaced)),
        },
    )
    .await?;
    Ok(())
}

async fn current_meta(
    tx: &mut Tx<'_>,
    thread_id: i64,
) -> Result<Map<String, Value>, WorkThreadError> {
    let values = sqlx::query_as!(
        MetaValues,
        r#"SELECT t.title, t.goal, t.status, t.branch, t.worktree,
                  array_remove(array_agg(other.slug ORDER BY other.slug), NULL) AS "depends_on!",
                  c.criteria_text AS "acceptance_criteria?"
             FROM work.threads t
             LEFT JOIN work.thread_acceptance_criteria c ON c.thread_id = t.id
             LEFT JOIN work.thread_dependencies d ON d.thread_id = t.id
             LEFT JOIN work.threads other ON other.id = d.depends_on_thread_id
            WHERE t.id = $1
            GROUP BY t.id, c.criteria_text"#,
        thread_id,
    )
    .fetch_one(&mut **tx)
    .await?;
    match serde_json::to_value(&values).map_err(PersistError::from)? {
        Value::Object(fields) => Ok(fields),
        _ => Ok(Map::new()),
    }
}

fn replaced(before: Map<String, Value>, after: &Map<String, Value>) -> Map<String, Value> {
    before
        .into_iter()
        .filter(|(name, value)| !is_empty(value) && after.get(name) != Some(value))
        .collect()
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

fn replaced_text(replaced: &Map<String, Value>) -> String {
    let lines: Vec<String> = replaced
        .iter()
        .map(|(name, value)| match value {
            Value::String(text) => format!("{name}: {text}"),
            Value::Array(items) => {
                let items: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                format!("{name}: {}", items.join(", "))
            }
            other => format!("{name}: {other}"),
        })
        .collect();
    lines.join("\n")
}
