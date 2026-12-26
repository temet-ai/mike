use chrono::{DateTime, Utc};
use sqlx::postgres::PgArguments;
use sqlx::{Arguments, Postgres, QueryBuilder};

use super::eligibility::{
    BACKOFF_ELAPSED, LEASE_FREE, MAY_HAVE_SOMETHING_TO_JUDGE, history_without_verdict,
    queued_without_verdict,
};
use crate::store::persistence::{PersistError, PersistHandle};

pub const JUDGE_LEASE_SECS: i32 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimScope {
    ClosedSince(DateTime<Utc>),
    Session(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryClaim<'a> {
    pub bundle_id: i64,
    pub since: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub held_back: &'a [i64],
    pub worth_judging: bool,
    pub limit: i64,
}

fn history_claim_query(claim: HistoryClaim<'_>) -> Result<QueryBuilder<Postgres>, PersistError> {
    let mut arguments = PgArguments::default();
    arguments
        .add(claim.bundle_id)
        .map_err(sqlx::Error::Encode)?;
    let mut query = QueryBuilder::with_arguments(
        "WITH picked AS (SELECT t.id, t.closed_at, EXISTS (
                SELECT 1 FROM memory.turn_verdicts o
                 WHERE o.operator_turn_id = t.id AND o.mode = 'live' AND o.reaction IS NOT NULL
             ) AS lost_its_verdict ",
        arguments,
    );
    query
        .push(history_without_verdict())
        .push(" ")
        .push(BACKOFF_ELAPSED)
        .push(" ")
        .push(LEASE_FREE)
        .push(" ")
        .push(if claim.worth_judging {
            MAY_HAVE_SOMETHING_TO_JUDGE
        } else {
            ""
        })
        .push(" AND t.closed_at >= ")
        .push_bind(claim.since)
        .push(" AND t.closed_at < ")
        .push_bind(claim.until)
        .push(" AND t.id <> ALL(")
        .push_bind(claim.held_back)
        .push(") ORDER BY lost_its_verdict DESC, t.closed_at DESC, t.id DESC LIMIT ")
        .push_bind(claim.limit)
        .push(
            " FOR UPDATE OF t SKIP LOCKED
        ), leased AS (
            UPDATE memory.operator_turns u
               SET judge_claimed_until = now() + make_interval(secs => ",
        )
        .push_bind(JUDGE_LEASE_SECS)
        .push(
            "::int)
              FROM picked
             WHERE u.id = picked.id
            RETURNING u.id
        )
        SELECT picked.id
          FROM picked
          JOIN leased ON leased.id = picked.id
         ORDER BY picked.lost_its_verdict DESC, picked.closed_at DESC, picked.id DESC",
        );
    Ok(query)
}

fn lease_claim_query(
    bundle_id: i64,
    scope: ClaimScope,
    limit: i64,
) -> Result<QueryBuilder<Postgres>, PersistError> {
    let mut arguments = PgArguments::default();
    arguments.add(bundle_id).map_err(sqlx::Error::Encode)?;
    let mut query =
        QueryBuilder::with_arguments("WITH picked AS (SELECT t.id, t.closed_at ", arguments);
    query
        .push(queued_without_verdict())
        .push(" ")
        .push(BACKOFF_ELAPSED)
        .push(" ")
        .push(LEASE_FREE);
    match scope {
        ClaimScope::ClosedSince(since) => {
            query.push(" AND t.closed_at >= ").push_bind(since);
        }
        ClaimScope::Session(session_db_id) => {
            query.push(" AND t.session_id = ").push_bind(session_db_id);
        }
    }
    query
        .push(" ORDER BY t.closed_at ASC, t.id ASC LIMIT ")
        .push_bind(limit)
        .push(
            " FOR UPDATE OF t SKIP LOCKED
        ), leased AS (
            UPDATE memory.operator_turns u
               SET judge_claimed_until = now() + make_interval(secs => ",
        )
        .push_bind(JUDGE_LEASE_SECS)
        .push(
            "::int)
              FROM picked
             WHERE u.id = picked.id
            RETURNING u.id
        )
        SELECT picked.id, picked.closed_at
          FROM picked
          JOIN leased ON leased.id = picked.id
         ORDER BY picked.closed_at ASC, picked.id ASC",
        );
    Ok(query)
}

impl PersistHandle {
    #[cfg(any(test, feature = "test-seams"))]
    pub(super) async fn claim_judge_turns(
        &self,
        bundle_id: i64,
        scope: ClaimScope,
        limit: i64,
    ) -> Result<Vec<i64>, PersistError> {
        let claimed = self
            .claim_judge_turns_dated(bundle_id, scope, limit)
            .await?;
        Ok(claimed.into_iter().map(|(id, _)| id).collect())
    }

    pub async fn claim_history_turns(
        &self,
        claim: HistoryClaim<'_>,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("claim_history_turns", async move {
            Ok(history_claim_query(claim)?
                .build_query_scalar::<i64>()
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn history_turns_worth_judging(
        &self,
        bundle_id: i64,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<i64, PersistError> {
        crate::metrics::time_db("history_turns_worth_judging", async move {
            let mut arguments = PgArguments::default();
            arguments.add(bundle_id).map_err(sqlx::Error::Encode)?;
            let mut query = QueryBuilder::<Postgres>::with_arguments("SELECT count(*) ", arguments);
            query
                .push(history_without_verdict())
                .push(" ")
                .push(MAY_HAVE_SOMETHING_TO_JUDGE)
                .push(" AND t.closed_at >= ")
                .push_bind(since)
                .push(" AND t.closed_at < ")
                .push_bind(until);
            Ok(query.build_query_scalar().fetch_one(&self.pool).await?)
        })
        .await
    }

    pub async fn a_live_turn_waits(
        &self,
        closed_after: DateTime<Utc>,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("a_live_turn_waits", async move {
            Ok(sqlx::query_scalar(
                "SELECT EXISTS (
                     SELECT 1 FROM memory.operator_turns t
                      WHERE t.judge_queued_at > now() - interval '10 minutes'
                        AND t.closed_at >= $1)",
            )
            .bind(closed_after)
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn claim_judge_turns_dated(
        &self,
        bundle_id: i64,
        scope: ClaimScope,
        limit: i64,
    ) -> Result<Vec<(i64, DateTime<Utc>)>, PersistError> {
        Ok(lease_claim_query(bundle_id, scope, limit)?
            .build_query_as::<(i64, DateTime<Utc>)>()
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn renew_judge_leases(&self, turn_ids: &[i64]) -> Result<u64, PersistError> {
        crate::metrics::time_db("renew_judge_leases", async move {
            let renewed = sqlx::query!(
                "UPDATE memory.operator_turns
                    SET judge_claimed_until = now() + make_interval(secs => $2::int)
                  WHERE id = ANY($1) AND judge_claimed_until IS NOT NULL",
                turn_ids,
                JUDGE_LEASE_SECS,
            )
            .execute(&self.pool)
            .await?;
            Ok::<_, PersistError>(renewed.rows_affected())
        })
        .await
    }

    pub async fn release_judge_leases(&self, turn_ids: &[i64]) -> Result<u64, PersistError> {
        crate::metrics::time_db("release_judge_leases", async move {
            let released = sqlx::query!(
                "UPDATE memory.operator_turns
                    SET judge_claimed_until = NULL
                  WHERE id = ANY($1) AND judge_claimed_until IS NOT NULL",
                turn_ids,
            )
            .execute(&self.pool)
            .await?;
            Ok::<_, PersistError>(released.rows_affected())
        })
        .await
    }
}
