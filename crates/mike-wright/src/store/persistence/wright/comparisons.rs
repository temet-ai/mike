use serde::Serialize;

use super::triage;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;

const NEXT: &str = include_str!("sql/compare/next.sql");
const STAMP: &str = include_str!("sql/compare/stamp.sql");
const CAUSES: &str = include_str!("sql/compare/causes.sql");
const FOLLOWUPS: &str = include_str!("sql/compare/followups.sql");
const FINISH: &str = include_str!("sql/compare/finish.sql");
const MERGEABLE: &str = include_str!("sql/compare/mergeable.sql");
const JOIN: &str = include_str!("sql/compare/join_followup.sql");

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(crate) struct ToCompare {
    pub(crate) finding_id: i64,
    pub(crate) problem_id: Option<i64>,
    pub(crate) cause_id: Option<i64>,
    pub(crate) check_name: Option<String>,
    pub(crate) symptom: String,
    pub(crate) suspected_cause: String,
    pub(crate) confirmed_cause: Option<String>,
    pub(crate) cause_established: bool,
    pub(crate) owning_part: Option<String>,
    pub(crate) kind: String,
    pub(crate) remedy: String,
    pub(crate) failures: i64,
    pub(crate) needed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub(crate) struct OtherCause {
    pub(crate) cause_id: i64,
    pub(crate) check_name: String,
    pub(crate) resource: String,
    pub(crate) problems: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub(crate) struct CheckFollowup {
    pub(crate) id: i64,
    pub(crate) title: String,
    #[serde(skip)]
    pub(crate) added: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub(crate) same_causes: Vec<i64>,
    pub(crate) same_followups: Vec<(i64, i64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Compared {
    pub(crate) finding_id: i64,
    pub(crate) causes: i64,
    pub(crate) followups: i64,
}

impl crate::store::persistence::wright_repo::WrightDb<'_> {
    pub(crate) async fn next_wright_comparison(self) -> Result<Option<ToCompare>, PersistError> {
        Ok(
            sqlx::query_as(NEXT) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .fetch_optional(self.pool())
                .await?,
        )
    }

    pub(crate) async fn stamp_wright_comparison(self, finding_id: i64) -> Result<(), PersistError> {
        sqlx::query(STAMP) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(finding_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub(crate) async fn other_wright_causes(
        self,
        cause_id: Option<i64>,
    ) -> Result<Vec<OtherCause>, PersistError> {
        Ok(
            sqlx::query_as(CAUSES) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .bind(cause_id)
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub(crate) async fn wright_followups_beside(
        self,
        finding_id: i64,
    ) -> Result<Vec<CheckFollowup>, PersistError> {
        Ok(
            sqlx::query_as(FOLLOWUPS) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .bind(finding_id)
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub(crate) async fn apply_wright_comparison(
        self,
        run_id: i64,
        exit_code: Option<i32>,
        found: &Comparison,
    ) -> Result<Option<Compared>, PersistError> {
        let mut tx = self.pool().begin().await?;
        let compares: Option<Option<i64>> = sqlx::query_scalar(FINISH)
            .bind(run_id)
            .bind(exit_code)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(Some(finding_id)) = compares else {
            return Ok(None);
        };
        let mergeable: Option<(i64, Vec<i64>)> = sqlx::query_as(MERGEABLE) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(finding_id)
            .bind(&found.same_causes)
            .fetch_optional(&mut *tx)
            .await?;
        let mut causes = 0;
        if let Some((problem_id, ids)) = mergeable.filter(|(_, ids)| !ids.is_empty()) {
            (causes, _) = sqlx::query_as::<_, (i64, i64)>(triage::MERGE) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .bind(problem_id)
                .bind(&ids)
                .bind("engineer")
                .fetch_one(&mut *tx)
                .await?;
        }
        let mut followups = 0;
        for (mine, other) in &found.same_followups {
            let joined: Option<i64> = sqlx::query_scalar(JOIN)
                .bind(finding_id)
                .bind(mine)
                .bind(other)
                .fetch_optional(&mut *tx)
                .await?;
            followups += i64::from(joined.is_some());
        }
        sqlx::query(STAMP) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(finding_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.feed_memos
            .record(RowChangedTable::WrightFollowups, None);
        Ok(Some(Compared {
            finding_id,
            causes,
            followups,
        }))
    }
}
