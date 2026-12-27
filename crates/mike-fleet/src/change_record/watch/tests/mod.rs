use crate::store::persistence::fleet_repo::FleetPersist as _;
mod as_it_was;
mod asked;
pub mod authors;
mod brought;
pub mod drill;
pub mod feed;
pub mod idle;
mod left_open;
mod model;
pub mod proof;
pub mod pure;
pub mod pushes;
pub mod ref_authors;
pub mod refs_moves;
mod scene;
pub mod scope;
pub mod shell;
mod supervision;
mod unanswered;
pub mod wakes;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use super::{Checkout, Git, Running, WatchConfig, start};
use crate::change_record::{ChangeEvent, ChangeKind, ChangeQuery};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

const AUTHOR: &str = "[user]\n\temail = t@example.com\n\tname = t\n";
const READY_WITHIN: Duration = Duration::from_secs(10);
const RECORDED_WITHIN: Duration = Duration::from_secs(15);
const FLAG_EVERY: Duration = Duration::from_millis(5);
const RECORD_EVERY: Duration = Duration::from_millis(20);

pub struct Repo {
    _dir: TempDir,
    pub root: String,
    pub git: Git,
}

impl Repo {
    pub fn write(&self, path: &str, text: &str) -> anyhow::Result<()> {
        let full = self.git.absolute(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(full, text)?;
        Ok(())
    }

    pub async fn git(&self, args: &[&str]) -> anyhow::Result<String> {
        let raw = self.git.run(args).await?;
        Ok(String::from_utf8_lossy(&raw).trim().to_string())
    }
}

pub async fn repo() -> anyhow::Result<Repo> {
    let dir = tempfile::tempdir()?;
    let root = std::fs::canonicalize(dir.path())?
        .to_string_lossy()
        .into_owned();
    let git = Git::new(root.clone());
    let repo = Repo {
        _dir: dir,
        root,
        git,
    };
    repo.git(&["init", "-q", "-b", "main"]).await?;
    let config = repo.git.absolute(".git/config");
    let own = std::fs::read_to_string(&config)?;
    std::fs::write(&config, format!("{own}{AUTHOR}"))?;
    repo.write(".gitignore", "target/\nnode_modules/\n")?;
    repo.write("src/a.txt", "one")?;
    repo.git(&["add", "."]).await?;
    repo.git(&["commit", "-q", "-m", "base"]).await?;
    Ok(repo)
}

pub struct Db {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub project_id: i64,
}

pub async fn db(root: &str) -> anyhow::Result<Option<Db>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let persist = db.persist().await?;
    let project_id = seed_project(persist.pool(), root).await?;
    Ok(Some(Db {
        db,
        persist,
        project_id,
    }))
}

pub fn quick(notifications: bool) -> WatchConfig {
    WatchConfig {
        notifications,
        debounce: Duration::from_millis(100),
        backstop: Duration::from_secs(3600),
        fallback_poll: Duration::from_millis(400),
        author_delay: Duration::from_millis(200),
        edit_window: Duration::from_secs(30),
        hold_retries: false,
        skip_temporary: false,
        catch_up: None,
    }
}

pub async fn with_remote(repo: &Repo) -> anyhow::Result<TempDir> {
    let remote = tempfile::tempdir()?;
    let url = remote.path().to_string_lossy().into_owned();
    repo.git(&["init", "-q", "--bare", &url]).await?;
    repo.git(&["remote", "add", "origin", &url]).await?;
    repo.git(&["push", "-q", "origin", "main"]).await?;
    Ok(remote)
}

pub async fn watching(db: &Db, repo: &Repo, config: WatchConfig) -> anyhow::Result<Running> {
    watching_root(db, &repo.root, config).await
}

pub async fn watching_root(db: &Db, root: &str, config: WatchConfig) -> anyhow::Result<Running> {
    let running = start(
        db.persist.clone(),
        Checkout {
            root: root.to_owned(),
            project_id: db.project_id,
        },
        config,
        CancellationToken::new(),
    );
    let began = Instant::now();
    while began.elapsed() < READY_WITHIN {
        if running.stats.ready.load(Ordering::Acquire) {
            return Ok(running);
        }
        anyhow::ensure!(
            !running.handle.is_finished(),
            "the watcher of {root} ended before it was ready"
        );
        tokio::time::sleep(FLAG_EVERY).await;
    }
    anyhow::bail!("the watcher of {root} was not ready within 10 s")
}

pub async fn events(db: &Db, root: &str) -> anyhow::Result<Vec<ChangeEvent>> {
    Ok(db
        .persist
        .fleet()
        .change_events_after(&ChangeQuery::everything_after(root, 0, 1000))
        .await?)
}

pub async fn wait_for<F>(
    db: &Db,
    root: &str,
    what: &str,
    done: F,
) -> anyhow::Result<Vec<ChangeEvent>>
where
    F: Fn(&[ChangeEvent]) -> bool,
{
    let began = Instant::now();
    let mut seen = Vec::new();
    while began.elapsed() < RECORDED_WITHIN {
        seen = events(db, root).await?;
        if done(&seen) {
            return Ok(seen);
        }
        tokio::time::sleep(RECORD_EVERY).await;
    }
    let shown: Vec<(ChangeKind, Vec<String>, serde_json::Value)> = seen
        .iter()
        .map(|e| (e.kind, e.paths.clone(), e.detail.clone()))
        .collect();
    anyhow::bail!("waited 15 s for {what}; the record holds {shown:?}")
}

pub fn with_path<'a>(events: &'a [ChangeEvent], path: &str) -> Vec<&'a ChangeEvent> {
    events
        .iter()
        .filter(|e| e.paths.iter().any(|p| p == path))
        .collect()
}

pub async fn stop(running: Running, db: Db) -> anyhow::Result<()> {
    running.token.cancel();
    tokio::time::timeout(Duration::from_secs(10), running.handle).await??;
    db.db.cleanup().await
}
