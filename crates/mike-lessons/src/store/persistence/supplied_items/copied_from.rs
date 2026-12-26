use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::store::persistence::PersistError;
use crate::store::persistence::lessons_repo::LessonsDb;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopiedFrom {
    pub parent: Uuid,
    pub at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct Origins {
    claude_args: Option<Value>,
    launched_at: Option<DateTime<Utc>>,
    reported_parent: Option<Uuid>,
    first_seen: Option<DateTime<Utc>>,
}

impl LessonsDb<'_> {
    pub async fn copied_from(self, session: Uuid) -> Result<Option<CopiedFrom>, PersistError> {
        crate::metrics::time_db("copied_from", async move {
            let origins: Origins = sqlx::query_as(
                "SELECT l.claude_args, l.created_at AS launched_at,
                        p.session_uuid AS reported_parent, s.first_seen
                   FROM (SELECT 1) AS one
                   LEFT JOIN LATERAL (
                        SELECT claude_args, created_at
                          FROM launch.launches
                         WHERE session_uuid = $1
                         ORDER BY created_at, id
                         LIMIT 1) l ON true
                   LEFT JOIN sessions.sessions s
                          ON s.session_uuid = $1 AND s.parent_via = 'fork'
                   LEFT JOIN sessions.sessions p ON p.id = s.parent_session_id",
            )
            .bind(session)
            .fetch_one(self.pool())
            .await?;
            Ok(origins.copy().filter(|copy| copy.parent != session))
        })
        .await
    }
}

impl Origins {
    fn copy(&self) -> Option<CopiedFrom> {
        let launched = self.claude_args.as_ref().and_then(forked_from);
        let copy = |(parent, at)| CopiedFrom { parent, at };
        launched
            .zip(self.launched_at)
            .or(self.reported_parent.zip(self.first_seen))
            .map(copy)
    }
}

fn forked_from(claude_args: &Value) -> Option<Uuid> {
    let args: Vec<&str> = claude_args
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if !args.contains(&"--fork-session") {
        return None;
    }
    args.iter()
        .enumerate()
        .find_map(|(at, arg)| match *arg {
            "--resume" | "-r" => args.get(at + 1).copied(),
            joined => joined.strip_prefix("--resume="),
        })?
        .parse()
        .ok()
}

#[cfg(test)]
#[path = "copied_from_tests.rs"]
mod copied_from_tests;
