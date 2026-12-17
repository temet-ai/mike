use std::path::Path;

use uuid::Uuid;

use super::is_transient_folder;
use super::place::PlacementSource;
use crate::store::persistence::session_parent::scratchpad_parent_session;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::workspace::checkouts::project_for_repo;
use crate::workspace::git_repo::{RepoIdentity, repo_identity_bounded};

pub(super) async fn linked_worktree(cwd: &str) -> Option<RepoIdentity> {
    repo_identity_bounded(Path::new(cwd))
        .await
        .filter(|identity| identity.checkout_root != identity.main_root)
}

fn takes_its_repositorys_project(worktree: &RepoIdentity) -> bool {
    let root = format!("{}/", worktree.checkout_root.to_string_lossy());
    is_transient_folder(&root) && !root.contains("/.local/state/")
}

impl PersistHandle {
    pub(super) async fn project_without_location(
        &self,
        session: Uuid,
        machine: Uuid,
        cwd: &str,
    ) -> Result<Option<(i64, PlacementSource)>, PersistError> {
        if let Some(project) = self.parent_project(session, cwd).await? {
            return Ok(Some((project, PlacementSource::ParentProject)));
        }
        Ok(self
            .temporary_worktree_project(machine, cwd)
            .await?
            .map(|project| (project, PlacementSource::Repo)))
    }

    async fn parent_project(&self, session: Uuid, cwd: &str) -> Result<Option<i64>, PersistError> {
        let Some(parent) = scratchpad_parent_session(cwd).filter(|parent| *parent != session)
        else {
            return Ok(None);
        };
        Ok(sqlx::query_scalar!(
            r#"SELECT COALESCE(p.merged_into_id, p.id) AS "project!"
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE s.session_uuid = $1 AND s.project_resolution <> 'unresolved'
                  AND p.project_path <> $2"#,
            parent,
            super::SENTINEL_PATH,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    async fn temporary_worktree_project(
        &self,
        machine: Uuid,
        cwd: &str,
    ) -> Result<Option<i64>, PersistError> {
        let Some(worktree) = linked_worktree(cwd).await else {
            return Ok(None);
        };
        if !takes_its_repositorys_project(&worktree) {
            return Ok(None);
        }
        project_for_repo(self, machine, &worktree).await
    }
}
