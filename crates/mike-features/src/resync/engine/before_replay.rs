use std::collections::HashMap;

use sqlx::{Postgres, QueryBuilder};

use super::row::SourceRow;
use super::{Class, ResyncEngine, ResyncError, TableSpec};

const BODY_COLUMNS: [TableSpec; 3] = [
    final_rows(
        "requests.requests",
        &[
            "predecessor_rule_id",
            "transformation_manifest",
            "author_kind_id",
            "request_body_size",
            "request_envelope",
            "sent_envelope",
            "sent_message_count",
        ],
    ),
    final_rows("requests.messages", &["cache_control"]),
    final_rows(
        "responses.responses",
        &["stream_blocks_gapped", "message_extras"],
    ),
];

const MANUAL_SOURCE: i64 = 1;

const fn final_rows(name: &'static str, columns: &'static [&'static str]) -> TableSpec {
    TableSpec {
        name,
        columns,
        fks: &[],
        natural_key: None,
        class: Class::InsertAlways,
        on_conflict: None,
    }
}

impl ResyncEngine {
    pub async fn pass_over_rows_migrations_wrote(&self) -> Result<(), ResyncError> {
        sqlx::query(
            "INSERT INTO sync.cursor (table_name, last_local_id)
             SELECT seeded.table_name, max(seeded.id)
               FROM (SELECT 'overrides.overrides' AS table_name, id, created_at
                       FROM overrides.overrides
                     UNION ALL
                     SELECT 'overrides.revisions', id, created_at
                       FROM overrides.revisions) AS seeded
              WHERE seeded.created_at IN (SELECT installed_on FROM _sqlx_migrations)
              GROUP BY seeded.table_name
             ON CONFLICT (table_name) DO NOTHING",
        )
        .execute(&self.source)
        .await?;
        self.map_seeded_overrides().await
    }

    async fn map_seeded_overrides(&self) -> Result<(), ResyncError> {
        let seeded: Vec<(i64, String, Option<String>)> = sqlx::query_as(
            "SELECT id, lane, agent_name FROM overrides.overrides
              WHERE source_id = $1 AND created_at IN (SELECT installed_on FROM _sqlx_migrations)",
        )
        .bind(MANUAL_SOURCE)
        .fetch_all(&self.source)
        .await?;
        let mut local_ids = Vec::with_capacity(seeded.len());
        let mut lanes = Vec::with_capacity(seeded.len());
        let mut agent_names = Vec::with_capacity(seeded.len());
        for (local_id, lane, agent_name) in seeded {
            local_ids.push(local_id);
            lanes.push(lane);
            agent_names.push(agent_name);
        }
        let mappings: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT s.local_id, o.id
               FROM unnest($2::bigint[], $3::text[], $4::text[]) AS s(local_id, lane, agent_name)
               JOIN overrides.overrides o
                 ON o.source_id = $1 AND o.lane = s.lane
                AND o.agent_name IS NOT DISTINCT FROM s.agent_name",
        )
        .bind(MANUAL_SOURCE)
        .bind(&local_ids)
        .bind(&lanes)
        .bind(&agent_names)
        .fetch_all(&self.dest)
        .await?;
        self.record_id_map("overrides.overrides", &mappings).await
    }

    pub async fn complete_rows_an_older_mike_drained(&self) -> Result<(), ResyncError> {
        for spec in &BODY_COLUMNS {
            let drained_to = self.read_cursor(spec.name).await?;
            if drained_to == 0 {
                continue;
            }
            let remote_ids = self.load_id_map(spec.name).await?;
            let mut done_to = 0;
            while done_to < drained_to {
                let rows = self.read_batch(spec, done_to).await?;
                let Some(last) = rows.last().map(|row| row.local_id) else {
                    break;
                };
                self.complete_rows(spec, &remote_ids, &rows).await?;
                done_to = last;
            }
        }
        Ok(())
    }

    async fn complete_rows(
        &self,
        spec: &TableSpec,
        remote_ids: &HashMap<i64, i64>,
        rows: &[SourceRow],
    ) -> Result<(), ResyncError> {
        let drained: Vec<(i64, &SourceRow)> = rows
            .iter()
            .filter_map(|row| Some((*remote_ids.get(&row.local_id)?, row)))
            .collect();
        if drained.is_empty() {
            return Ok(());
        }
        let listed = |write: fn(&str) -> String| {
            let columns: Vec<String> = spec.columns.iter().copied().map(write).collect();
            columns.join(", ")
        };
        let assignments = listed(|c| format!("{c} = COALESCE(u.{c}, t.{c})"));
        let present = listed(|c| format!("t.{c}"));
        let completed = listed(|c| format!("COALESCE(u.{c}, t.{c})"));
        let mut update = QueryBuilder::<Postgres>::new("UPDATE ");
        update
            .push(spec.name)
            .push(" AS t SET ")
            .push(assignments)
            .push(" FROM (VALUES ");
        for (index, (remote_id, row)) in drained.iter().enumerate() {
            update.push(if index > 0 { ", (" } else { "(" });
            let mut cells = update.separated(", ");
            cells.push_bind(*remote_id);
            for column in spec.columns {
                row.push_cell(column, &mut cells)?;
            }
            cells.push_unseparated(")");
        }
        update
            .push(") AS u(id, ")
            .push(spec.columns.join(", "))
            .push(") WHERE t.id = u.id AND ROW(")
            .push(present)
            .push(") IS DISTINCT FROM ROW(")
            .push(completed)
            .push(")");
        update.build().execute(&self.dest).await?;
        Ok(())
    }
}
