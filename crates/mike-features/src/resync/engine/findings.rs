use std::collections::HashMap;

use serde_json::Value;
use sqlx::types::Json;

use super::{ResyncEngine, ResyncError};

const REQUESTS: &str = "requests.requests";
const DIAGNOSTICS: &str = "requests.diagnostics";
const REQUESTS_PER_BATCH: i64 = 500;

struct Carried {
    table: &'static str,
    read: &'static str,
    insert: &'static str,
}

macro_rules! carried {
    ($table:literal, $insert:expr) => {
        Carried {
            table: $table,
            read: concat!(
                "SELECT c.request_id, EXISTS (SELECT FROM requests.requests q WHERE q.id = c.request_id),
                        to_jsonb(c)
                   FROM ",
                $table,
                " c WHERE c.request_id IN (SELECT DISTINCT request_id FROM ",
                $table,
                " WHERE request_id > $1 ORDER BY request_id LIMIT $2)
                  ORDER BY c.request_id"
            ),
            insert: $insert,
        }
    };
}

const DECISIONS: Carried = carried!(
    "requests.diagnostic_decisions",
    "INSERT INTO requests.diagnostic_decisions
     SELECT * FROM jsonb_populate_recordset(NULL::requests.diagnostic_decisions, $1)
     ON CONFLICT (request_id, category, match_start) DO NOTHING"
);
const CUTS: Carried = carried!(
    "requests.response_cuts",
    "INSERT INTO requests.response_cuts
     SELECT * FROM jsonb_populate_recordset(NULL::requests.response_cuts, $1)
     ON CONFLICT (request_id) DO NOTHING"
);
const WITHDRAWALS: Carried = carried!(
    "requests.diagnostic_withdrawals",
    include_str!("withdrawals.sql")
);
const ALL: [Carried; 3] = [DECISIONS, CUTS, WITHDRAWALS];

const PENDING: &str = "
    WITH read AS (SELECT table_name, last_local_id FROM sync.cursor)
    SELECT EXISTS (SELECT FROM requests.diagnostic_decisions WHERE request_id > coalesce(
                      (SELECT last_local_id FROM read WHERE table_name = 'requests.diagnostic_decisions'), 0))
        OR EXISTS (SELECT FROM requests.response_cuts WHERE request_id > coalesce(
                      (SELECT last_local_id FROM read WHERE table_name = 'requests.response_cuts'), 0))
        OR EXISTS (SELECT FROM requests.diagnostic_withdrawals WHERE request_id > coalesce(
                      (SELECT last_local_id FROM read WHERE table_name = 'requests.diagnostic_withdrawals'), 0))";

#[cfg(test)]
pub const TABLES: [&str; 3] = [DECISIONS.table, CUTS.table, WITHDRAWALS.table];

type Row = (i64, bool, Json<Value>);

struct Ids {
    requests: HashMap<i64, i64>,
    diagnostics: HashMap<i64, i64>,
}

impl Ids {
    fn of_request(&self, table: &str, local_id: i64) -> Result<i64, ResyncError> {
        self.requests
            .get(&local_id)
            .copied()
            .ok_or_else(|| ResyncError::UnmappedFk {
                table: table.to_owned(),
                column: "request_id".to_owned(),
                references: REQUESTS.to_owned(),
                local_id,
            })
    }

    fn remapped(&self, table: &str, local_id: i64, mut row: Value) -> Result<Value, ResyncError> {
        row["request_id"] = self.of_request(table, local_id)?.into();
        let known = |map: &HashMap<i64, i64>, value: &Value| -> Value {
            let remote = value.as_i64().and_then(|local| map.get(&local));
            remote.copied().map_or(Value::Null, Value::from)
        };
        if let Some(delivered) = row.get_mut("delivered_request_id") {
            *delivered = known(&self.requests, delivered);
        }
        if let Some(finding) = row.get_mut("diagnostic_id") {
            *finding = known(&self.diagnostics, finding);
        }
        if let Some(record) = row.get_mut("record_id") {
            *record = Value::Null;
        }
        Ok(row)
    }
}

impl ResyncEngine {
    pub async fn replay_findings(&self) -> Result<Vec<(&'static str, u64)>, ResyncError> {
        if !self.has_pending_findings().await? {
            return Ok(ALL.map(|carried| (carried.table, 0)).into());
        }
        let ids = Ids {
            requests: self.load_id_map(REQUESTS).await?,
            diagnostics: self.load_id_map(DIAGNOSTICS).await?,
        };
        let mut replayed = Vec::with_capacity(ALL.len());
        for carried in &ALL {
            replayed.push((carried.table, self.replay_carried(carried, &ids).await?));
        }
        Ok(replayed)
    }

    pub async fn has_pending_findings(&self) -> Result<bool, ResyncError> {
        Ok(sqlx::query_scalar(PENDING).fetch_one(&self.source).await?)
    }

    async fn read_carried(&self, carried: &Carried) -> Result<Vec<Row>, ResyncError> {
        Ok(sqlx::query_as(carried.read)
            .bind(self.read_cursor(carried.table).await?)
            .bind(REQUESTS_PER_BATCH)
            .fetch_all(&self.source)
            .await?)
    }

    async fn insert_carried(
        &self,
        carried: &Carried,
        rows: Vec<Value>,
    ) -> Result<u64, ResyncError> {
        let inserted = sqlx::query(carried.insert)
            .bind(Json(rows))
            .execute(&self.dest)
            .await?;
        Ok(inserted.rows_affected())
    }

    async fn replay_carried(&self, carried: &Carried, ids: &Ids) -> Result<u64, ResyncError> {
        let mut total = 0;
        loop {
            let rows = self.read_carried(carried).await?;
            let Some(last) = rows.last().map(|(request_id, ..)| *request_id) else {
                return Ok(total);
            };
            let (stored, never_stored): (Vec<Row>, Vec<Row>) =
                rows.into_iter().partition(|(_, is_stored, _)| *is_stored);
            if !never_stored.is_empty() {
                tracing::warn!(
                    table = carried.table,
                    rows = never_stored.len(),
                    "resync: these rows belong to requests that were never stored"
                );
            }
            let remapped: Vec<Value> = stored
                .into_iter()
                .map(|(request_id, _, Json(row))| ids.remapped(carried.table, request_id, row))
                .collect::<Result<_, _>>()?;
            total += self.insert_carried(carried, remapped).await?;
            self.advance_cursor(carried.table, last).await?;
        }
    }
}
