use std::fmt;
use std::str::FromStr;

use serde::Serialize;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    Test,
    Build,
    Lint,
}

impl CheckKind {
    pub const ALL: [Self; 3] = [Self::Test, Self::Build, Self::Lint];

    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Build => "build",
            Self::Lint => "lint",
        }
    }
}

impl FromStr for CheckKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_db_str() == value)
            .ok_or_else(|| format!("unknown check kind {value:?}: use test, build or lint"))
    }
}

impl fmt::Display for CheckKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_db_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckSetter {
    Operator,
    Fleet,
}

impl CheckSetter {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Fleet => "fleet",
        }
    }

    fn from_db(value: &str) -> Self {
        if value == "fleet" {
            Self::Fleet
        } else {
            Self::Operator
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckCommand {
    pub command: String,
    pub set_by: CheckSetter,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProjectChecks {
    pub test: Option<CheckCommand>,
    pub build: Option<CheckCommand>,
    pub lint: Option<CheckCommand>,
}

impl ProjectChecks {
    pub fn get(&self, kind: CheckKind) -> Option<&CheckCommand> {
        match kind {
            CheckKind::Test => self.test.as_ref(),
            CheckKind::Build => self.build.as_ref(),
            CheckKind::Lint => self.lint.as_ref(),
        }
    }

    fn slot(&mut self, kind: CheckKind) -> &mut Option<CheckCommand> {
        match kind {
            CheckKind::Test => &mut self.test,
            CheckKind::Build => &mut self.build,
            CheckKind::Lint => &mut self.lint,
        }
    }
}

impl PersistHandle {
    pub async fn project_checks(&self, project_id: i64) -> Result<ProjectChecks, PersistError> {
        let rows = sqlx::query!(
            "SELECT c.kind, c.command, c.set_by FROM projects.project_checks c
              WHERE c.project_id =
                    (SELECT COALESCE(merged_into_id, id) FROM projects.projects WHERE id = $1)",
            project_id,
        )
        .fetch_all(self.pool())
        .await?;
        let mut checks = ProjectChecks::default();
        for row in rows {
            if let Ok(kind) = row.kind.parse::<CheckKind>() {
                *checks.slot(kind) = Some(CheckCommand {
                    command: row.command,
                    set_by: CheckSetter::from_db(&row.set_by),
                });
            }
        }
        Ok(checks)
    }

    pub async fn set_project_check(
        &self,
        project_id: i64,
        kind: CheckKind,
        command: &str,
        set_by: CheckSetter,
    ) -> Result<bool, PersistError> {
        let command = command.trim();
        if command.is_empty() {
            return Err(PersistError::DataInvariant(format!(
                "the {kind} command is empty; clear it instead"
            )));
        }
        let written = sqlx::query_scalar!(
            r#"INSERT INTO projects.project_checks AS c (project_id, kind, command, set_by)
               SELECT COALESCE(p.merged_into_id, p.id), $2, $3, $4
                 FROM projects.projects p WHERE p.id = $1
               ON CONFLICT (project_id, kind) DO UPDATE
                  SET command = EXCLUDED.command, set_by = EXCLUDED.set_by, updated_at = now()
                WHERE (c.set_by = 'fleet' OR EXCLUDED.set_by = 'operator')
                  AND (c.command, c.set_by) IS DISTINCT FROM (EXCLUDED.command, EXCLUDED.set_by)
               RETURNING 1 AS "written!""#,
            project_id,
            kind.as_db_str(),
            command,
            set_by.as_db_str(),
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(written.is_some())
    }

    pub async fn clear_project_check(
        &self,
        project_id: i64,
        kind: CheckKind,
    ) -> Result<bool, PersistError> {
        let cleared = sqlx::query!(
            "DELETE FROM projects.project_checks
              WHERE kind = $2 AND project_id =
                    (SELECT COALESCE(merged_into_id, id) FROM projects.projects WHERE id = $1)",
            project_id,
            kind.as_db_str(),
        )
        .execute(self.pool())
        .await?;
        Ok(cleared.rows_affected() > 0)
    }
}
