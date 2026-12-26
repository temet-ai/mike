use chrono::{DateTime, Utc};

use crate::change_record::placed::Placed;
use crate::change_record::{SeenPath, ShellRun, ToolCallNaming};
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq)]
pub struct EditCall {
    pub session_id: i64,
    pub tool_use_id: i64,
    pub tool_name: String,
    pub at: DateTime<Utc>,
    pub ran_from: DateTime<Utc>,
    pub ran_to: Option<DateTime<Utc>>,
    pub failed: Option<bool>,
    pub input: Option<serde_json::Value>,
}

impl EditCall {
    pub fn naming(&self) -> ToolCallNaming {
        ToolCallNaming {
            session_id: self.session_id,
            tool_use_id: self.tool_use_id,
            tool_name: self.tool_name.clone(),
            at: self.at,
        }
    }
}

const REPORTED_SHA_CHARS: usize = 7;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct NamedShellCall {
    pub session_id: i64,
    pub tool_use_id: i64,
    pub started: DateTime<Utc>,
    pub finished: Option<DateTime<Utc>>,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn shell_calls_naming_path(
        self,
        checkout: &str,
        (relative, absolute): (&str, &str),
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        placed: &Placed,
    ) -> Result<Vec<NamedShellCall>, PersistError> {
        let (sessions, folders) = placed.columns();
        crate::metrics::time_db("change_record_shell_calls_naming_path", async move {
            let rows = sqlx::query_file_as!(
                NamedShellCall,
                "src/store/persistence/change_record/shell_calls_naming_path.sql",
                checkout,
                relative,
                absolute,
                from,
                to,
                &sessions,
                &folders,
                placed.by_present_folder(),
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn pushes_that_reported(
        self,
        tip: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<NamedShellCall>, PersistError> {
        let short: String = tip.chars().take(REPORTED_SHA_CHARS).collect();
        if short.len() < REPORTED_SHA_CHARS || !short.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("change_record_pushes_that_reported", async move {
            Ok(
                sqlx::query_as::<_, NamedShellCall>(include_str!("pushes_that_reported.sql"))
                    .bind(short)
                    .bind(from)
                    .bind(to)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn paths_seen_by(
        self,
        session: i64,
        since: DateTime<Utc>,
    ) -> Result<Vec<SeenPath>, PersistError> {
        crate::metrics::time_db("change_record_paths_seen_by", async move {
            let rows = sqlx::query_file_as!(
                SeenPath,
                "src/store/persistence/change_record/paths_seen_by.sql",
                session,
                since,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn tool_calls_naming_path(
        self,
        path: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<EditCall>, PersistError> {
        crate::metrics::time_db("change_record_tool_calls_naming_path", async move {
            let rows = sqlx::query_file_as!(
                EditCall,
                "src/store/persistence/change_record/tool_calls_naming_path.sql",
                path,
                from,
                to,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn shell_commands_running(
        self,
        checkout: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        placed: &Placed,
    ) -> Result<Vec<ShellRun>, PersistError> {
        let (sessions, folders) = placed.columns();
        crate::metrics::time_db("change_record_shell_commands_running", async move {
            let rows = sqlx::query_file_as!(
                ShellRun,
                "src/store/persistence/change_record/shell_commands_running.sql",
                checkout,
                from,
                to,
                &sessions,
                &folders,
                placed.by_present_folder(),
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn sessions_in_folders(
        self,
        folders: &[String],
        from: DateTime<Utc>,
    ) -> Result<Vec<(i64, String)>, PersistError> {
        crate::metrics::time_db("change_record_sessions_in_folders", async move {
            let rows = sqlx::query_file!(
                "src/store/persistence/change_record/sessions_in_folders.sql",
                folders,
                from,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| (row.session_id, row.cwd))
                .collect())
        })
        .await
    }
}
