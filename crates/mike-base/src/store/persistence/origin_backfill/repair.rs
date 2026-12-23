use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::Serialize;

use super::super::turn_lifecycle::inheritance::attribute_requests;
use super::super::{PersistError, PersistHandle};
use super::typed_prompts::{TypedPrompt, Window};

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
    from_turn_id: Option<i64>,
    next_start_id: Option<i64>,
    waits: bool,
}

struct OpenedTurn {
    turn_id: i64,
    from_turn_id: Option<i64>,
    next_start_id: Option<i64>,
}

struct Cuts {
    turn_ids: Vec<i64>,
    first_cut_ids: Vec<i64>,
}

fn first_cuts(splits: &[Split]) -> Cuts {
    let mut first: BTreeMap<i64, i64> = BTreeMap::new();
    for split in splits {
        if let Some(turn_id) = split.from_turn_id {
            first
                .entry(turn_id)
                .and_modify(|id| *id = (*id).min(split.request_id))
                .or_insert(split.request_id);
        }
    }
    Cuts {
        turn_ids: first.keys().copied().collect(),
        first_cut_ids: first.values().copied().collect(),
    }
}

async fn plan_splits(
    conn: &mut sqlx::PgConnection,
    prompts: &[TypedPrompt],
) -> Result<Vec<Split>, PersistError> {
    let (ids, openers): (Vec<i64>, Vec<String>) = prompts
        .iter()
        .filter_map(|prompt| Some((prompt.request_id, prompt.opened_by?.to_string())))
        .unzip();
    Ok(sqlx::query_file_as!(
        Split,
        "src/store/persistence/origin_backfill/split_plan.sql",
        &ids,
        &openers,
    )
    .fetch_all(conn)
    .await?)
}

async fn relabel(
    conn: &mut sqlx::PgConnection,
    prompts: &[&TypedPrompt],
) -> Result<u64, PersistError> {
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
    Ok(rows.len() as u64)
}

async fn open_turns(
    conn: &mut sqlx::PgConnection,
    splits: &[Split],
) -> Result<Vec<OpenedTurn>, PersistError> {
    let ids: Vec<i64> = splits.iter().map(|split| split.request_id).collect();
    let openers: Vec<String> = splits.iter().map(|split| split.opened_by.clone()).collect();
    let next: Vec<Option<i64>> = splits.iter().map(|split| split.next_start_id).collect();
    let rows = sqlx::query_file!(
        "src/store/persistence/origin_backfill/open_turns.sql",
        &ids,
        &openers,
        &next as &[Option<i64>],
    )
    .fetch_all(conn)
    .await?;
    let turns: BTreeMap<i64, i64> = rows
        .into_iter()
        .map(|row| (row.request_id, row.turn_id))
        .collect();
    Ok(splits
        .iter()
        .filter_map(|split| {
            Some(OpenedTurn {
                turn_id: *turns.get(&split.request_id)?,
                from_turn_id: split.from_turn_id,
                next_start_id: split.next_start_id,
            })
        })
        .collect())
}

async fn move_requests(
    conn: &mut sqlx::PgConnection,
    opened: &[OpenedTurn],
) -> Result<(), PersistError> {
    let turns: Vec<i64> = opened.iter().map(|turn| turn.turn_id).collect();
    let from: Vec<Option<i64>> = opened.iter().map(|turn| turn.from_turn_id).collect();
    let next: Vec<Option<i64>> = opened.iter().map(|turn| turn.next_start_id).collect();
    sqlx::query_file!(
        "src/store/persistence/origin_backfill/move_requests.sql",
        &turns,
        &from as &[Option<i64>],
        &next as &[Option<i64>],
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn follow_agents(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    cuts: &Cuts,
) -> Result<(), PersistError> {
    let detached = sqlx::query_file!(
        "src/store/persistence/origin_backfill/detach_agents.sql",
        &cuts.turn_ids,
        &cuts.first_cut_ids,
    )
    .fetch_all(&mut **tx)
    .await?;
    let ids: Vec<i64> = detached.iter().map(|row| row.request_id).collect();
    let turns: Vec<i64> = detached.iter().map(|row| row.from_turn_id).collect();
    attribute_requests(tx, &ids).await?;
    sqlx::query!(
        "UPDATE requests.requests r
            SET operator_turn_id = p.turn_id
           FROM unnest($1::bigint[], $2::bigint[]) AS p(request_id, turn_id)
          WHERE r.id = p.request_id
            AND r.operator_turn_id IS NULL",
        &ids,
        &turns,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn settle(
    conn: &mut sqlx::PgConnection,
    cuts: &Cuts,
    opened: &[OpenedTurn],
) -> Result<(), PersistError> {
    let turns: Vec<i64> = opened.iter().map(|turn| turn.turn_id).collect();
    let from: Vec<Option<i64>> = opened.iter().map(|turn| turn.from_turn_id).collect();
    sqlx::query_file!(
        "src/store/persistence/origin_backfill/settle_turns.sql",
        &cuts.turn_ids,
        &cuts.first_cut_ids,
        &turns,
        &from as &[Option<i64>],
    )
    .execute(&mut *conn)
    .await?;
    let recount: Vec<i64> = cuts.turn_ids.iter().chain(&turns).copied().collect();
    sqlx::query!(
        "SELECT 1 AS refreshed FROM (SELECT memory.refresh_inherited_turns($1)) refresh",
        &recount,
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE memory.turn_facts SET max_request_id = 0 WHERE operator_turn_id = ANY($1)",
        &cuts.turn_ids,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM memory.semantic_items WHERE operator_turn_id = ANY($1) AND kind = 'turn_ending'",
        &cuts.turn_ids,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

impl PersistHandle {
    pub async fn repair_typed_prompts(
        &self,
        prompts: &[TypedPrompt],
    ) -> Result<RepairOutcome, PersistError> {
        let mut outcome = RepairOutcome::default();
        if prompts.is_empty() {
            return Ok(outcome);
        }
        let mut tx = self.pool().begin().await?;
        sqlx::query!("SET LOCAL jit = off")
            .execute(&mut *tx)
            .await?;
        let planned = plan_splits(&mut tx, prompts).await?;
        outcome.sessions_waiting = planned
            .iter()
            .filter(|split| split.waits)
            .map(|split| split.session_id)
            .collect();
        let ready: Vec<&TypedPrompt> = prompts
            .iter()
            .filter(|prompt| !outcome.sessions_waiting.contains(&prompt.session_id))
            .collect();
        let splits: Vec<Split> = planned
            .into_iter()
            .filter(|split| !outcome.sessions_waiting.contains(&split.session_id))
            .collect();
        outcome.relabelled = relabel(&mut tx, &ready).await?;
        let opened = open_turns(&mut tx, &splits).await?;
        if !opened.is_empty() {
            let cuts = first_cuts(&splits);
            move_requests(&mut tx, &opened).await?;
            follow_agents(&mut tx, &cuts).await?;
            settle(&mut tx, &cuts, &opened).await?;
            outcome.turns_opened = opened.len() as u64;
            outcome.turns_shortened = cuts.turn_ids.len() as u64;
        }
        outcome.sessions_changed = splits.iter().map(|split| split.session_id).collect();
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
#[path = "repair_tests.rs"]
mod tests;
