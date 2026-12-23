use sqlx::{Postgres, QueryBuilder};

use super::super::PersistError;
use super::EvaluationListRow;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EvaluationFilter {
    pub session_uuid: uuid::Uuid,
    pub steerer_id: Option<i64>,
    pub mode: Option<String>,
    pub status: Option<String>,
    pub before_id: Option<i64>,
    pub limit: i64,
}

const LIST_SELECT: &str = "WITH filtered AS (
    SELECT e.id, e.uuid, e.steerer_id, st.name AS steerer_name, st.kind AS steerer_kind,
           e.operator_turn_id, e.status, e.mode, e.question, e.trigger_point,
           e.trigger_request_id, e.bundle_id, e.intervention_uuid, e.dispatched_at,
           e.resolved_at, e.verdict_json, e.confidence, e.reason, e.outcome_label,
           e.label_source, e.labelled_at, e.label_evidence,
           count(*) OVER () AS total_count
      FROM steering.evaluations e
      JOIN steering.steerers st ON st.id = e.steerer_id
     WHERE e.session_id = ";

const LIST_TAIL: &str = ")
SELECT f.id, f.uuid, f.steerer_id, f.steerer_name, f.steerer_kind, f.operator_turn_id, f.status,
       f.mode, f.question, f.trigger_point, f.trigger_request_id, f.bundle_id,
       f.intervention_uuid, f.dispatched_at, f.resolved_at, f.verdict_json, f.confidence,
       f.reason, f.outcome_label, f.label_source, f.labelled_at, f.label_evidence, f.total_count
  FROM filtered f
 WHERE f.id < ";

fn page_query(
    session_db_id: i64,
    f: &EvaluationFilter,
    before_id: Option<i64>,
    limit: i64,
) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(LIST_SELECT);
    qb.push_bind(session_db_id);
    if let Some(steerer_id) = f.steerer_id {
        qb.push(" AND e.steerer_id = ").push_bind(steerer_id);
    }
    if let Some(mode) = &f.mode {
        qb.push(" AND e.mode = ").push_bind(mode);
    }
    if let Some(status) = &f.status {
        qb.push(" AND e.status = ").push_bind(status);
    }
    qb.push(LIST_TAIL).push_bind(before_id.unwrap_or(i64::MAX));
    qb.push(" ORDER BY f.id DESC LIMIT ").push_bind(limit);
    qb
}

#[derive(sqlx::FromRow)]
struct CountedRow {
    #[sqlx(flatten)]
    row: EvaluationListRow,
    total_count: i64,
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    async fn evaluation_page(
        self,
        f: &EvaluationFilter,
        before_id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<CountedRow>, PersistError> {
        let Some(session_db_id) = self.session_row_id(f.session_uuid).await? else {
            return Ok(Vec::new());
        };
        Ok(page_query(session_db_id, f, before_id, limit)
            .build_query_as::<CountedRow>()
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn list_session_evaluations(
        self,
        f: &EvaluationFilter,
    ) -> Result<(Vec<EvaluationListRow>, i64), PersistError> {
        crate::metrics::time_db("list_session_evaluations", async move {
            let rows = self.evaluation_page(f, f.before_id, f.limit).await?;
            let total = match rows.first() {
                Some(r) => r.total_count,
                None if f.before_id.is_some() => self
                    .evaluation_page(f, None, 1)
                    .await?
                    .first()
                    .map_or(0, |r| r.total_count),
                None => 0,
            };
            Ok((rows.into_iter().map(|r| r.row).collect(), total))
        })
        .await
    }

    pub async fn count_session_evaluations(
        self,
        f: &EvaluationFilter,
    ) -> Result<i64, PersistError> {
        let probe = EvaluationFilter {
            before_id: None,
            limit: 1,
            ..f.clone()
        };
        Ok(self.list_session_evaluations(&probe).await?.1)
    }
}
