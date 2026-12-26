use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::super::operator_turns::projection::{
    ProjectionMode, ProjectionParams, project_turn_outcomes_on,
};
use super::super::{PersistError, PersistHandle};
use super::typed_prompts::Window;
use crate::session_state::kind::is_claude_scratch;
use crate::session_state::origin::drives_the_process;
use crate::wire::genuine::SessionPromptFacts;

const WITHOUT_A_VERDICT: ProjectionParams = ProjectionParams {
    live_bundle_id: 0,
    confidence_threshold: 0.0,
    mode: ProjectionMode::ResetWithoutVerdict,
    session_judge_live_bundle_id: 0,
};

#[derive(Debug, Clone, sqlx::FromRow)]
struct OperatorTurn {
    turn_id: i64,
    session_id: i64,
    created_at: DateTime<Utc>,
    session_uuid: Uuid,
    cwd: Option<String>,
    origin_header: Option<String>,
    user_agent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    Header,
    Client,
    ScratchFolder,
    Named,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgramTurn {
    pub turn_id: i64,
    pub session_id: i64,
    pub created_at: DateTime<Utc>,
    pub evidence: Evidence,
}

impl OperatorTurn {
    fn evidence(&self) -> Option<Evidence> {
        let by_client = SessionPromptFacts::of(self.user_agent.as_deref(), None);
        if drives_the_process(self.origin_header.as_deref(), self.session_uuid) {
            Some(Evidence::Header)
        } else if by_client.run_by_a_program {
            Some(Evidence::Client)
        } else if self.cwd.as_deref().is_some_and(is_claude_scratch) {
            Some(Evidence::ScratchFolder)
        } else {
            None
        }
    }

    fn as_a_programs(&self, named: &[i64]) -> Option<ProgramTurn> {
        let evidence = self
            .evidence()
            .or_else(|| named.contains(&self.turn_id).then_some(Evidence::Named))?;
        Some(ProgramTurn {
            turn_id: self.turn_id,
            session_id: self.session_id,
            created_at: self.created_at,
            evidence,
        })
    }
}

impl PersistHandle {
    pub async fn operator_turns_a_program_typed(
        &self,
        (from, until): Window,
        named: &[i64],
    ) -> Result<Vec<ProgramTurn>, PersistError> {
        crate::metrics::time_db("operator_turns_a_program_typed", async move {
            let turns = sqlx::query_file_as!(
                OperatorTurn,
                "src/store/persistence/origin_backfill/late_origins.sql",
                from,
                until,
                named,
            )
            .fetch_all(self.pool())
            .await?;
            Ok(turns
                .iter()
                .filter_map(|turn| turn.as_a_programs(named))
                .collect())
        })
        .await
    }

    pub async fn take_back_program_turns(
        &self,
        turns: &[ProgramTurn],
    ) -> Result<Vec<i64>, PersistError> {
        if turns.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = turns.iter().map(|turn| turn.turn_id).collect();
        crate::metrics::time_db("take_back_program_turns", async move {
            let mut tx = self.pool().begin().await?;
            let filed = sqlx::query_file_scalar!(
                "src/store/persistence/origin_backfill/take_back.sql",
                &ids,
            )
            .fetch_all(&mut *tx)
            .await?;
            project_turn_outcomes_on(&mut tx, &filed, &WITHOUT_A_VERDICT).await?;
            tx.commit().await?;
            Ok(filed)
        })
        .await
    }

    pub async fn file_as_a_persons_turns(&self, ids: &[i64]) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("file_as_a_persons_turns", async move {
            Ok(sqlx::query_file_scalar!(
                "src/store/persistence/origin_backfill/file_as_a_persons.sql",
                ids,
            )
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "late_origins_tests.rs"]
mod tests;
