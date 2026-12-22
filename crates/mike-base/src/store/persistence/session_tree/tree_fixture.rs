use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use uuid::Uuid;

use super::admit::{SightedVia, Sighting};
use crate::store::persistence::workspace::RegisterWorkspaceSession;

pub(crate) use crate::store::persistence::project_state::fixture::Fixture;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct Row {
    pub(crate) id: i64,
    pub(crate) project_id: i64,
    pub(crate) machine_uuid: Option<Uuid>,
    pub(crate) location_uuid: Option<Uuid>,
}

pub(crate) async fn row(fx: &Fixture, session: Uuid) -> anyhow::Result<Option<Row>> {
    Ok(sqlx::query_as::<_, Row>(
        "SELECT id, project_id, machine_uuid, location_uuid FROM sessions.sessions
          WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_optional(fx.handle.pool())
    .await?)
}

pub(crate) async fn locations_at(fx: &Fixture, root: &str) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM projects.locations WHERE root_path = $1")
            .bind(root.trim_end_matches('/'))
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

pub(crate) fn sighting(fx: &Fixture, session: Uuid, via: SightedVia) -> Sighting {
    Sighting {
        session_uuid: session,
        machine_uuid: fx.machine,
        project_id: None,
        cwd: None,
        via,
        admits: false,
        first: crate::session_state::FirstSight::default(),
    }
}

pub(crate) fn registration(session_uuid: Uuid, cwd: &str) -> RegisterWorkspaceSession<'_> {
    RegisterWorkspaceSession {
        session_uuid,
        project_path: None,
        cwd,
        worktree: None,
        registered_via: "hook",
        intent: None,
        role: None,
        name: None,
        instructions: None,
        pid: None,
    }
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

pub(crate) struct Repo {
    _tmp: tempfile::TempDir,
    pub(crate) root: PathBuf,
    origin: String,
}

impl Repo {
    pub(crate) fn new() -> anyhow::Result<Self> {
        let tmp = tempfile::Builder::new()
            .prefix("session-tree-")
            .tempdir_in(crate::store::persistence::test_support::crate_dir())?;
        let root = fs::canonicalize(tmp.path())?.join("repo");
        fs::create_dir_all(root.join("src"))?;
        git(&root, &["init", "-q"])?;
        let origin = format!(
            "git@github.com:temet-ai/tree-{}.git",
            Uuid::new_v4().simple()
        );
        git(&root, &["remote", "add", "origin", &origin])?;
        git(&root, &["commit", "-q", "--allow-empty", "-m", "init"])?;
        Ok(Self {
            _tmp: tmp,
            root,
            origin,
        })
    }

    pub(crate) fn root(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    pub(crate) fn origin(&self) -> String {
        crate::workspace::git_repo::normalize_remote(&self.origin)
    }

    pub(crate) fn add_worktree(&self, at: &Path) -> anyhow::Result<String> {
        let at = at.to_string_lossy().into_owned();
        git(&self.root, &["worktree", "add", "-q", "--detach", &at])?;
        Ok(at)
    }

    pub(crate) fn clone_to(&self, at: &Path) -> anyhow::Result<String> {
        let at = at.to_string_lossy().into_owned();
        git(&self.root, &["clone", "-q", ".", &at])?;
        git(
            Path::new(&at),
            &["remote", "set-url", "origin", &self.origin],
        )?;
        Ok(at)
    }

    pub(crate) fn cwd(&self) -> String {
        self.root.join("src").to_string_lossy().into_owned()
    }
}
