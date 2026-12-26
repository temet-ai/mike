use serde_json::{Value, json};

use super::learning::NewExample;
use crate::store::persistence::{PersistError, PersistHandle};

pub fn as_seen(example: &NewExample, detail: Value) -> Value {
    json!({
        "point": example.point,
        "axis": example.axis,
        "item_key": example.item_key,
        "state": "settled",
        "value": example.target,
        "writer": example.writer,
        "source": example.source,
        "source_version": example.source_version,
        "source_key": example.source_key,
        "assisted": false,
        "partial": true,
        "observed_at": example.available_at,
        "available_at": example.available_at,
        "detail": detail,
        "withdrawn": false,
    })
}

pub async fn observe_examples(
    persist: &PersistHandle,
    seen: impl IntoIterator<Item = (&NewExample, Value)>,
) -> Result<i64, PersistError> {
    let rows: Vec<Value> = seen
        .into_iter()
        .map(|(example, detail)| as_seen(example, detail))
        .collect();
    if rows.is_empty() {
        return Ok(0);
    }
    crate::metrics::time_db("observe_examples", async move {
        Ok(sqlx::query_scalar("SELECT decisions.observe($1)")
            .bind(Value::Array(rows))
            .fetch_one(persist.pool())
            .await?)
    })
    .await
}

#[cfg(test)]
#[path = "seen_tests.rs"]
mod tests;
