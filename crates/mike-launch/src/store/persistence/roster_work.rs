use std::collections::HashMap;

use crate::scoped_work::{ActorId, Executor, SubjectRef, WorkClaim, WorkKey};
use crate::store::persistence::scoped_work::{complete_claim, lock_claim};

use super::PersistError;
use super::launch_repo::LaunchDb;
use super::roster_side_call::{RecentTurn, RosterCandidate, RosterWindow, SideCallRoster};

pub const ACTOR: &str = "roster_side_call";

#[derive(Debug, Clone)]
pub struct RosterJob {
    pub claim: WorkClaim,
    pub candidate: RosterCandidate,
    pub turns: Vec<RecentTurn>,
}

pub struct RosterCompletion {
    pub committed: bool,
    pub updated: bool,
}

struct ClaimRow {
    work_id: i64,
    generation: i64,
    fence: i64,
    expires_at: chrono::DateTime<chrono::Utc>,
    input_turn_id: Option<i64>,
    input_changed_at: chrono::DateTime<chrono::Utc>,
    session_id: i64,
    session_uuid: uuid::Uuid,
    title: Option<String>,
    last_closed_at: chrono::DateTime<chrono::Utc>,
    goal: Option<String>,
    next_steps: Option<String>,
    display_name: Option<String>,
    goal_source: Option<String>,
}

impl LaunchDb<'_> {
    pub async fn claim_roster_work(
        self,
        executor: Executor,
        window: RosterWindow,
    ) -> Result<Vec<RosterJob>, PersistError> {
        self.recover_session_work(ACTOR).await?;
        crate::session_state::actors::calls::refresh_cap(&self);
        let kinds: Vec<String> = window
            .kinds
            .iter()
            .map(|kind| kind.as_str().to_owned())
            .collect();
        let mut tx = self.pool.begin().await?;
        retire(&mut tx, window.lookback_hours, &kinds).await?;
        let rows = claim_rows(&mut tx, executor, window, &kinds).await?;
        let ids: Vec<i64> = rows.iter().map(|row| row.session_id).collect();
        let mut turns = recent_turns(&mut tx, &ids).await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|row| RosterJob {
                claim: WorkClaim {
                    id: row.work_id,
                    key: WorkKey {
                        subject: SubjectRef::Session(row.session_id),
                        actor: ActorId {
                            kind: ACTOR.to_owned(),
                            instance: "default".to_owned(),
                        },
                        purpose: "identity".to_owned(),
                    },
                    generation: row.generation,
                    fence: row.fence,
                    executor,
                    expires_at: row.expires_at,
                    input_turn_id: row.input_turn_id,
                    input_changed_at: row.input_changed_at,
                },
                candidate: RosterCandidate {
                    session_id: row.session_id,
                    session_uuid: row.session_uuid,
                    title: row.title,
                    last_closed_at: row.last_closed_at,
                    goal: row.goal,
                    next_steps: row.next_steps,
                    display_name: row.display_name,
                    goal_source: row.goal_source,
                },
                turns: turns.remove(&row.session_id).unwrap_or_default(),
            })
            .collect())
    }

    pub async fn complete_roster_work(
        self,
        claim: &WorkClaim,
        roster: SideCallRoster<'_>,
    ) -> Result<RosterCompletion, PersistError> {
        if claim.session_id() != roster.session_id {
            return Err(PersistError::DataInvariant(
                "roster result has a different work subject".to_owned(),
            ));
        }
        let mut tx = self.pool.begin().await?;
        if !lock_claim(&mut tx, claim).await? {
            tx.rollback().await?;
            return Ok(RosterCompletion {
                committed: false,
                updated: false,
            });
        }
        let outcome = write_result(&mut tx, claim, roster).await?;
        complete_claim(&mut tx, claim, outcome, 15 * 60).await?;
        tx.commit().await?;
        Ok(RosterCompletion {
            committed: true,
            updated: outcome == "roster_updated",
        })
    }
}

async fn claim_rows(
    connection: &mut sqlx::PgConnection,
    executor: Executor,
    window: RosterWindow,
    kinds: &[String],
) -> Result<Vec<ClaimRow>, PersistError> {
    let uncounted: Vec<String> = crate::session_state::actors::UNCOUNTED_ACTORS
        .iter()
        .map(|actor| (*actor).to_owned())
        .collect();
    Ok(sqlx::query_file_as!(
        ClaimRow,
        "src/store/persistence/roster_claim.sql",
        window.lookback_hours,
        window.settle_secs,
        window.min_gap_minutes,
        window.limit,
        kinds,
        executor.machine,
        executor.boot_id,
        crate::session_state::actors::cap(),
        &uncounted,
    )
    .fetch_all(connection)
    .await?)
}

async fn retire(
    connection: &mut sqlx::PgConnection,
    lookback_hours: i32,
    kinds: &[String],
) -> Result<(), PersistError> {
    sqlx::query_file!(
        "src/store/persistence/roster_retire.sql",
        lookback_hours,
        kinds
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn recent_turns(
    connection: &mut sqlx::PgConnection,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<RecentTurn>>, PersistError> {
    let mut turns: HashMap<i64, Vec<RecentTurn>> = HashMap::new();
    for row in sqlx::query_file!(
        "src/store/persistence/roster_claim_turns.sql",
        ids,
        3_i64,
        1500_i32
    )
    .fetch_all(connection)
    .await?
    {
        turns.entry(row.session_id).or_default().push(RecentTurn {
            closed_at: row.closed_at,
            user_prompt: row.user_prompt,
            final_text: row.final_text,
            files_touched: row.files_touched,
        });
    }
    Ok(turns)
}

async fn write_result(
    connection: &mut sqlx::PgConnection,
    claim: &WorkClaim,
    roster: SideCallRoster<'_>,
) -> Result<&'static str, PersistError> {
    sqlx::query!(
        "SELECT set_config('mike.roster_work_id', $1, true) AS work_id, set_config('mike.roster_fence', $2, true) AS fence",
        claim.id.to_string(), claim.fence.to_string(),
    ).fetch_one(&mut *connection).await?;
    let result = sqlx::query_file!(
        "src/store/persistence/roster_complete.sql",
        roster.session_id,
        roster.goal,
        roster.next_steps,
        roster.display_name,
        roster.read_through,
    )
    .execute(connection)
    .await?;
    Ok(if result.rows_affected() == 1 {
        "roster_updated"
    } else {
        "operator_update_preserved"
    })
}
