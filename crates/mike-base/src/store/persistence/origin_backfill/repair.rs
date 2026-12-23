use std::collections::{BTreeMap, BTreeSet, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::postgres::types::PgInterval;

use super::super::operator_turns::judgment::IDLE_TURN_THRESHOLD;
use super::super::turn_lifecycle::inheritance::attribute_requests;
use super::super::{PersistError, PersistHandle};
use super::typed_prompts::{TypedPrompt, Window};

const AGENT_REQUESTS_AT_ONCE: usize = 1000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RepairOutcome {
    pub relabelled: u64,
    pub turns_opened: u64,
    pub turns_shortened: u64,
    pub sessions_waiting: BTreeSet<i64>,
    pub sessions_changed: BTreeSet<i64>,
}

impl RepairOutcome {
    pub fn absorb(&mut self, other: RepairOutcome) {
        self.relabelled += other.relabelled;
        self.turns_opened += other.turns_opened;
        self.turns_shortened += other.turns_shortened;
        self.sessions_waiting.extend(other.sessions_waiting);
        self.sessions_changed.extend(other.sessions_changed);
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct Split {
    request_id: i64,
    session_id: i64,
    opened_by: String,
    before_turn_id: Option<i64>,
    cuts: bool,
    next_start_id: Option<i64>,
    closed_at: DateTime<Utc>,
    evidence_request_id: Option<i64>,
    waits: bool,
}

struct OpenedTurn {
    turn_id: i64,
    next_start_id: Option<i64>,
}

#[derive(Debug, Default)]
struct Relabelled {
    request_ids: Vec<i64>,
    session_ids: BTreeSet<i64>,
}

#[derive(Debug, sqlx::FromRow)]
struct Moved {
    request_id: i64,
    session_id: i64,
    from_turn_id: Option<i64>,
}

fn first_by_key(pairs: impl Iterator<Item = (i64, i64)>) -> (Vec<i64>, Vec<i64>) {
    let mut first: BTreeMap<i64, i64> = BTreeMap::new();
    for (key, request_id) in pairs {
        first
            .entry(key)
            .and_modify(|id| *id = (*id).min(request_id))
            .or_insert(request_id);
    }
    first.into_iter().unzip()
}

async fn lock_repairs(conn: &mut sqlx::PgConnection) -> Result<(), PersistError> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('origin_backfill.typed_prompts', 0)) AS locked"
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn plan_splits(
    conn: &mut sqlx::PgConnection,
    prompts: &[TypedPrompt],
) -> Result<Vec<Split>, PersistError> {
    let (ids, openers): (Vec<i64>, Vec<String>) = prompts
        .iter()
        .filter_map(|prompt| Some((prompt.request_id, prompt.opened_by?.to_string())))
        .unzip();
    let joining: Vec<i64> = prompts
        .iter()
        .filter(|prompt| {
            matches!(
                prompt.new_origin.as_deref(),
                Some("primary" | "primary_first")
            )
        })
        .map(|prompt| prompt.request_id)
        .collect();
    let idle = PgInterval {
        months: 0,
        days: 0,
        microseconds: IDLE_TURN_THRESHOLD.as_micros() as i64,
    };
    Ok(sqlx::query_file_as!(
        Split,
        "src/store/persistence/origin_backfill/split_plan.sql",
        &ids,
        &openers,
        idle,
        &joining,
    )
    .fetch_all(conn)
    .await?)
}

async fn relabel(
    conn: &mut sqlx::PgConnection,
    prompts: &[&TypedPrompt],
) -> Result<Relabelled, PersistError> {
    let payload: Vec<serde_json::Value> = prompts
        .iter()
        .filter(|prompt| prompt.new_origin.is_some())
        .map(|prompt| {
            serde_json::json!({
                "request_id": prompt.request_id,
                "new_origin": prompt.new_origin,
                "new_author": prompt.new_author,
            })
        })
        .collect();
    let rows = sqlx::query_file!(
        "src/store/persistence/origin_backfill/relabel.sql",
        serde_json::Value::Array(payload),
    )
    .fetch_all(&mut *conn)
    .await?;
    let instances: Vec<i64> = rows.iter().filter_map(|row| row.instance_id).collect();
    sqlx::query!(
        "DELETE FROM agents.instances i
          WHERE i.id = ANY($1)
            AND i.dispatch_id IS NULL
            AND NOT EXISTS (
                SELECT 1 FROM requests.requests r WHERE r.agent_instance_id = i.id)",
        &instances,
    )
    .execute(&mut *conn)
    .await?;
    Ok(Relabelled {
        request_ids: rows.iter().map(|row| row.request_id).collect(),
        session_ids: rows.iter().map(|row| row.session_id).collect(),
    })
}

async fn open_turns(
    conn: &mut sqlx::PgConnection,
    splits: &[Split],
) -> Result<Vec<OpenedTurn>, PersistError> {
    let ids: Vec<i64> = splits.iter().map(|split| split.request_id).collect();
    let openers: Vec<String> = splits.iter().map(|split| split.opened_by.clone()).collect();
    let closed: Vec<DateTime<Utc>> = splits.iter().map(|split| split.closed_at).collect();
    let evidence: Vec<Option<i64>> = splits
        .iter()
        .map(|split| split.evidence_request_id)
        .collect();
    let rows = sqlx::query_file!(
        "src/store/persistence/origin_backfill/open_turns.sql",
        &ids,
        &openers,
        &closed,
        &evidence as &[Option<i64>],
    )
    .fetch_all(conn)
    .await?;
    let next: BTreeMap<i64, Option<i64>> = splits
        .iter()
        .map(|split| (split.request_id, split.next_start_id))
        .collect();
    Ok(rows
        .into_iter()
        .map(|row| OpenedTurn {
            turn_id: row.turn_id,
            next_start_id: next.get(&row.request_id).copied().flatten(),
        })
        .collect())
}

async fn move_requests(
    conn: &mut sqlx::PgConnection,
    opened: &[OpenedTurn],
    relabelled: &[i64],
) -> Result<Vec<Moved>, PersistError> {
    let turns: Vec<i64> = opened.iter().map(|turn| turn.turn_id).collect();
    let next: Vec<Option<i64>> = opened.iter().map(|turn| turn.next_start_id).collect();
    Ok(sqlx::query_file_as!(
        Moved,
        "src/store/persistence/origin_backfill/move_requests.sql",
        &turns,
        &next as &[Option<i64>],
        relabelled,
    )
    .fetch_all(conn)
    .await?)
}

async fn follow_agents(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    moved: &[Moved],
    changed: &BTreeSet<i64>,
) -> Result<Vec<i64>, PersistError> {
    let (sessions, first_moved) =
        first_by_key(moved.iter().map(|row| (row.session_id, row.request_id)));
    let changed: Vec<i64> = changed.iter().copied().collect();
    let detached = sqlx::query_file!(
        "src/store/persistence/origin_backfill/detach_agents.sql",
        &sessions,
        &first_moved,
        &changed,
    )
    .fetch_all(&mut **tx)
    .await?;
    let ids: Vec<i64> = detached.iter().map(|row| row.request_id).collect();
    let turns: Vec<Option<i64>> = detached.iter().map(|row| row.from_turn_id).collect();
    for some in ids.chunks(AGENT_REQUESTS_AT_ONCE) {
        attribute_requests(tx, some).await?;
    }
    sqlx::query!(
        "UPDATE requests.requests r
            SET operator_turn_id = p.turn_id
           FROM unnest($1::bigint[], $2::bigint[]) AS p(request_id, turn_id)
          WHERE r.id = p.request_id
            AND p.turn_id IS NOT NULL
            AND r.operator_turn_id IS NULL",
        &ids,
        &turns as &[Option<i64>],
    )
    .execute(&mut **tx)
    .await?;
    Ok(ids)
}

async fn turns_now_holding(
    conn: &mut sqlx::PgConnection,
    request_ids: &[i64],
) -> Result<Vec<i64>, PersistError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT r.operator_turn_id AS "turn_id!"
             FROM requests.requests r
            WHERE r.id = ANY($1) AND r.operator_turn_id IS NOT NULL"#,
        request_ids,
    )
    .fetch_all(conn)
    .await?)
}

async fn settle(
    conn: &mut sqlx::PgConnection,
    splits: &[Split],
    changed: &BTreeSet<i64>,
) -> Result<u64, PersistError> {
    let (cut, first_cuts) = first_by_key(
        splits
            .iter()
            .filter(|split| split.cuts)
            .filter_map(|split| Some((split.before_turn_id?, split.request_id))),
    );
    let others: Vec<i64> = changed
        .iter()
        .copied()
        .filter(|turn_id| cut.binary_search(turn_id).is_err())
        .collect();
    sqlx::query_file!(
        "src/store/persistence/origin_backfill/settle_turns.sql",
        &cut,
        &first_cuts,
        &others,
    )
    .execute(&mut *conn)
    .await?;
    let all: Vec<i64> = cut.iter().chain(&others).copied().collect();
    sqlx::query!(
        "SELECT 1 AS refreshed FROM (SELECT memory.refresh_inherited_turns($1)) refresh",
        &all,
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query_file!(
        "src/store/persistence/origin_backfill/forget_derived.sql",
        &all,
    )
    .execute(&mut *conn)
    .await?;
    Ok(cut.len() as u64)
}

async fn repair_sessions(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    prompts: &[&TypedPrompt],
    splits: &[Split],
) -> Result<RepairOutcome, PersistError> {
    let relabelled = relabel(tx, prompts).await?;
    let opened = open_turns(tx, splits).await?;
    let moved = move_requests(tx, &opened, &relabelled.request_ids).await?;
    let mut changed: BTreeSet<i64> = moved.iter().filter_map(|row| row.from_turn_id).collect();
    changed.extend(splits.iter().filter_map(|split| split.before_turn_id));
    let followed = follow_agents(tx, &moved, &changed).await?;
    let touched: Vec<i64> = moved
        .iter()
        .map(|row| row.request_id)
        .chain(followed)
        .chain(relabelled.request_ids.iter().copied())
        .collect();
    changed.extend(turns_now_holding(tx, &touched).await?);
    let turns_shortened = settle(tx, splits, &changed).await?;
    let mut sessions_changed = relabelled.session_ids;
    sessions_changed.extend(splits.iter().map(|split| split.session_id));
    Ok(RepairOutcome {
        relabelled: relabelled.request_ids.len() as u64,
        turns_opened: opened.len() as u64,
        turns_shortened,
        sessions_changed,
        ..RepairOutcome::default()
    })
}

impl PersistHandle {
    pub async fn repair_typed_prompts(
        &self,
        prompts: &[TypedPrompt],
    ) -> Result<RepairOutcome, PersistError> {
        if prompts.is_empty() {
            return Ok(RepairOutcome::default());
        }
        let mut tx = self.pool().begin().await?;
        sqlx::query!("SET LOCAL jit = off")
            .execute(&mut *tx)
            .await?;
        lock_repairs(&mut tx).await?;
        let planned = plan_splits(&mut tx, prompts).await?;
        let sessions_waiting: BTreeSet<i64> = planned
            .iter()
            .filter(|split| split.waits)
            .map(|split| split.session_id)
            .collect();
        let ready: Vec<&TypedPrompt> = prompts
            .iter()
            .filter(|prompt| !sessions_waiting.contains(&prompt.session_id))
            .collect();
        let splits: Vec<Split> = planned
            .into_iter()
            .filter(|split| !sessions_waiting.contains(&split.session_id))
            .collect();
        let outcome = RepairOutcome {
            sessions_waiting,
            ..repair_sessions(&mut tx, &ready, &splits).await?
        };
        tx.commit().await?;
        Ok(outcome)
    }

    pub async fn sessions_awaiting_turn_facts(
        &self,
        window: Window,
    ) -> Result<HashSet<i64>, PersistError> {
        Ok(sqlx::query_file_scalar!(
            "src/store/persistence/origin_backfill/awaiting_facts.sql",
            window.0,
            window.1,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .collect())
    }
}

#[cfg(test)]
#[path = "repair_ends_tests.rs"]
mod ends_tests;
#[cfg(test)]
#[path = "repair_test_support.rs"]
mod test_support;
#[cfg(test)]
#[path = "repair_tests.rs"]
mod tests;
