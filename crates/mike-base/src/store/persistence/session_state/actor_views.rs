use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::session_state::actors::SessionView;
use crate::session_state::{KindRule, LaunchedFor, Launcher, Lifecycle, SessionKind};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, sqlx::FromRow)]
struct ViewRow {
    session_id: i64,
    session_uuid: Option<Uuid>,
    kind: Option<String>,
    kind_rule: Option<String>,
    launcher: Option<String>,
    launched_for: Option<serde_json::Value>,
    lifecycle: Option<String>,
    last_active_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
    calls_24h: i64,
}

impl From<ViewRow> for SessionView {
    fn from(row: ViewRow) -> Self {
        SessionView {
            session_id: row.session_id,
            session_uuid: row.session_uuid,
            kind: row.kind.as_deref().and_then(SessionKind::parse),
            kind_rule: row.kind_rule.as_deref().and_then(KindRule::parse),
            launcher: row.launcher.as_deref().and_then(Launcher::parse),
            launched_for: Box::new(LaunchedFor::of_stored(row.launched_for.as_ref())),
            lifecycle: row
                .lifecycle
                .as_deref()
                .and_then(Lifecycle::parse)
                .unwrap_or(Lifecycle::Idle),
            last_active_at: row.last_active_at,
            ended_at: row.ended_at,
            calls_24h: row.calls_24h,
        }
    }
}

impl PersistHandle {
    pub async fn actor_views(&self, session_ids: &[i64]) -> Result<Vec<SessionView>, PersistError> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = session_ids.to_vec();
        crate::metrics::time_db("actor_views", async move {
            let rows: Vec<ViewRow> = sqlx::query_as(include_str!("actor_views.sql"))
                .bind(&ids)
                .bind(crate::session_state::actors::UNCOUNTED_ACTORS)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows.into_iter().map(SessionView::from).collect())
        })
        .await
    }
}

#[cfg(test)]
#[path = "actor_views_db_tests.rs"]
mod actor_views_db_tests;

#[cfg(test)]
#[path = "actor_figures_db_tests.rs"]
mod actor_figures_db_tests;
