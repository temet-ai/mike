use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use super::{LaunchListFilter, LaunchRow};
use crate::store::persistence::PersistError;

fn list_launches_builder(filter: &LaunchListFilter) -> QueryBuilder<Postgres> {
    let mut builder = QueryBuilder::new(include_str!("list_launches_select.sql"));
    let mut keyword = " WHERE ";
    if let Some(run_id) = &filter.run_id {
        builder.push(keyword).push("l.run_id = ").push_bind(run_id);
        keyword = " AND ";
    }
    if let Some(prefix) = &filter.run_id_prefix {
        builder
            .push(keyword)
            .push("starts_with(l.run_id, ")
            .push_bind(prefix)
            .push(")");
        keyword = " AND ";
    }
    if filter.open_only {
        builder.push(keyword).push("l.closed_at IS NULL");
        keyword = " AND ";
    }
    if let Some(backend) = &filter.backend {
        builder
            .push(keyword)
            .push("l.backend = ")
            .push_bind(backend);
    }
    builder
        .push(" ORDER BY l.created_at DESC, l.id DESC LIMIT ")
        .push_bind(filter.limit);
    builder
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSeatRow {
    pub kind: Option<String>,
    pub seat_role: Option<String>,
    pub run_id: Option<String>,
    pub seat: Option<String>,
    pub template_id: Option<i64>,
}

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn session_seat_row(
        self,
        session_uuid: Uuid,
    ) -> Result<Option<SessionSeatRow>, PersistError> {
        crate::metrics::time_db("launch_session_seat_row", async move {
            Ok(sqlx::query_as!(
                SessionSeatRow,
                r#"SELECT s.kind AS "kind?", s.seat_role AS "seat_role?",
                          la.run_id AS "run_id?", la.seat AS "seat?",
                          la.template_id AS "template_id?"
                     FROM (SELECT $1::uuid AS session_uuid) q
                     LEFT JOIN sessions.sessions s ON s.session_uuid = q.session_uuid
                     LEFT JOIN LATERAL (
                          SELECT l.run_id, l.seat, l.template_id
                            FROM launch.launches l
                           WHERE l.session_uuid = q.session_uuid
                           ORDER BY (l.closed_at IS NULL) DESC, l.created_at DESC, l.id DESC
                           LIMIT 1
                     ) la ON TRUE"#,
                session_uuid,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn find_launch_by_session(
        self,
        session_uuid: Uuid,
    ) -> Result<Option<LaunchRow>, PersistError> {
        crate::metrics::time_db("launch_find_launch_by_session", async move {
            let row = sqlx::query_file_as!(
                LaunchRow,
                "src/store/persistence/launch/find_launch_by_session.sql",
                session_uuid,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row)
        })
        .await
    }

    pub async fn list_launches(
        self,
        filter: &LaunchListFilter,
    ) -> Result<Vec<LaunchRow>, PersistError> {
        crate::metrics::time_db("launch_list_launches", async move {
            let rows = list_launches_builder(filter)
                .build_query_as::<LaunchRow>()
                .fetch_all(&self.pool)
                .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn count_open_launches(self, backend: &str) -> Result<i64, PersistError> {
        crate::metrics::time_db("launch_count_open_launches", async move {
            let count = sqlx::query_file_scalar!(
                "src/store/persistence/launch/count_open_launches.sql",
                backend,
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(count)
        })
        .await
    }

    pub async fn session_has_remote_control_channel(
        self,
        session_uuid: Uuid,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("launch_session_has_remote_control_channel", async move {
            let present = sqlx::query_file_scalar!(
                "src/store/persistence/launch/session_has_channel.sql",
                session_uuid,
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(present)
        })
        .await
    }

    pub async fn session_prompt_turn_seen(
        self,
        session_uuid: Uuid,
        since: chrono::DateTime<chrono::Utc>,
        prompt_prefix: &str,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("launch_session_prompt_turn_seen", async move {
            let seen = sqlx::query_file_scalar!(
                "src/store/persistence/launch/prompt_turn_seen.sql",
                session_uuid,
                since,
                prompt_prefix,
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(seen)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_id_prefix_filters_in_sql() {
        let filter = LaunchListFilter {
            run_id_prefix: Some("rule-audit-".to_owned()),
            open_only: true,
            ..LaunchListFilter::default()
        };
        let sql = list_launches_builder(&filter).sql().as_str().to_owned();
        assert!(
            sql.contains(" WHERE starts_with(l.run_id, $1) AND l.closed_at IS NULL"),
            "{sql}"
        );
    }
}
