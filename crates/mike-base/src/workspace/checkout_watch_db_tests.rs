use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use uuid::Uuid;

use crate::store::persistence::location_move::db_tests::Fixture;
use crate::workspace::checkouts::record_origins;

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

fn init_repo(path: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(path)?;
    git(path, &["init", "-q"])?;
    git(
        path,
        &[
            "remote",
            "add",
            "origin",
            "git@github.com:temet-ai/moved.git",
        ],
    )?;
    git(path, &["commit", "-q", "--allow-empty", "-m", "init"])
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

struct Disk {
    _tmp: tempfile::TempDir,
    base: PathBuf,
}

impl Disk {
    fn new() -> anyhow::Result<Self> {
        let tmp = tempfile::tempdir()?;
        let base = fs::canonicalize(tmp.path())?;
        Ok(Self { _tmp: tmp, base })
    }
}

async fn gone(f: &Fixture, location: Uuid) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT gone_at IS NOT NULL FROM projects.locations WHERE location_uuid = $1",
    )
    .bind(location)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn parent(f: &Fixture, location: Uuid) -> anyhow::Result<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT parent_location_uuid FROM projects.locations WHERE location_uuid = $1",
    )
    .bind(location)
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn watch_checkouts_missing_main_with_one_same_origin_candidate_moves_it() -> anyhow::Result<()>
{
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let (old_root, new_root) = (disk.base.join("old"), disk.base.join("new"));
    init_repo(&old_root)?;
    let old = f.location(&text(&old_root)).await?;
    let session = f.session(old).await?;
    record_origins(&f.handle, f.machine).await?;

    fs::rename(&old_root, &new_root)?;
    let arrived = f.location(&text(&new_root)).await?;
    let arrived_session = f.session(arrived).await?;
    record_origins(&f.handle, f.machine).await?;

    assert_eq!(f.root_of(old).await?, Some(text(&new_root)));
    assert_eq!(f.root_of(arrived).await?, None);
    assert_eq!(f.session_location(session).await?, Some(old));
    assert_eq!(f.session_location(arrived_session).await?, Some(old));
    assert!(!gone(&f, old).await?);
    Ok(())
}

#[tokio::test]
async fn watch_checkouts_removed_worktree_then_new_worktree_elsewhere_is_not_moved()
-> anyhow::Result<()> {
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let main_root = disk.base.join("main");
    let (first, second) = (disk.base.join("wt-one"), disk.base.join("wt-two"));
    init_repo(&main_root)?;
    git(&main_root, &["worktree", "add", "-q", &text(&first)])?;
    let main = f.location(&text(&main_root)).await?;
    let removed = f.location(&text(&first)).await?;
    record_origins(&f.handle, f.machine).await?;
    assert_eq!(parent(&f, removed).await?, Some(main));

    git(&main_root, &["worktree", "remove", &text(&first)])?;
    git(&main_root, &["worktree", "add", "-q", &text(&second)])?;
    let added = f.location(&text(&second)).await?;
    record_origins(&f.handle, f.machine).await?;

    assert_eq!(f.root_of(removed).await?, Some(text(&first)));
    assert!(gone(&f, removed).await?);
    assert_eq!(f.root_of(added).await?, Some(text(&second)));
    assert_eq!(parent(&f, added).await?, Some(main));
    assert_eq!(f.root_of(main).await?, Some(text(&main_root)));
    assert!(!gone(&f, main).await?);
    Ok(())
}

#[tokio::test]
async fn watch_checkouts_missing_main_with_two_candidates_is_left_gone() -> anyhow::Result<()> {
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let old_root = disk.base.join("old");
    init_repo(&old_root)?;
    let old = f.location(&text(&old_root)).await?;
    record_origins(&f.handle, f.machine).await?;

    fs::rename(&old_root, disk.base.join("renamed"))?;
    init_repo(&disk.base.join("clone"))?;
    f.location(&text(&disk.base.join("renamed"))).await?;
    f.location(&text(&disk.base.join("clone"))).await?;
    record_origins(&f.handle, f.machine).await?;

    assert_eq!(f.root_of(old).await?, Some(text(&old_root)));
    assert!(gone(&f, old).await?);
    Ok(())
}

fn fed(handle: &crate::store::persistence::PersistHandle) {
    let feed = crate::change_feed::ChangeFeed::new();
    let (_tx, rx) = tokio::sync::broadcast::channel(4);
    crate::change_feed::spawn_change_feed_for_tests(
        &feed,
        Some(handle),
        rx,
        tokio_util::sync::CancellationToken::new(),
        &tokio_util::task::TaskTracker::new(),
    );
}

async fn set(f: &Fixture, sql: &str, location: Uuid) -> anyhow::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(location)
        .execute(f.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn watch_checkouts_with_kept_rows_judges_a_move_on_fresh_presence() -> anyhow::Result<()> {
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let (old_root, clone_root) = (disk.base.join("old"), disk.base.join("clone"));
    init_repo(&old_root)?;
    let old = f.location(&text(&old_root)).await?;
    record_origins(&f.handle, f.machine).await?;
    set(
        &f,
        "UPDATE projects.locations SET present_at = now() - interval '1 hour'
          WHERE location_uuid = $1",
        old,
    )
    .await?;
    init_repo(&clone_root)?;
    let clone = f.location(&text(&clone_root)).await?;
    set(
        &f,
        "UPDATE projects.locations SET created_at = now() - interval '30 minutes'
          WHERE location_uuid = $1",
        clone,
    )
    .await?;
    fed(&f.handle);
    record_origins(&f.handle, f.machine).await?;

    fs::remove_dir_all(&old_root)?;
    record_origins(&f.handle, f.machine).await?;

    assert_eq!(
        f.root_of(old).await?,
        Some(text(&old_root)),
        "the clone was registered while the old checkout was still on disk"
    );
    assert!(gone(&f, old).await?);
    Ok(())
}

fn write(path: &Path, contents: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)?;
    Ok(())
}

fn instructed_checkout(root: &Path) -> anyhow::Result<()> {
    init_repo(root)?;
    git(
        root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )?;
    write(&root.join("CLAUDE.md"), "claude")?;
    write(&root.join("AGENTS.md"), "agents")?;
    write(&root.join(".claude/rules/a.md"), "rule")?;
    write(&root.join(".claude/agents/x.md"), "agent")?;
    write(&root.join(".claude/skills/s/SKILL.md"), "skill")
}

type FileRow = (String, String, String, i64, chrono::DateTime<chrono::Utc>);

async fn files(f: &Fixture, location: Uuid) -> anyhow::Result<Vec<FileRow>> {
    Ok(sqlx::query_as(
        r#"SELECT rel_path, kind, sha256, bytes, seen_at FROM projects.location_instruction_files
            WHERE location_uuid = $1 ORDER BY rel_path COLLATE "C""#,
    )
    .bind(location)
    .fetch_all(f.handle.pool())
    .await?)
}

async fn default_branch(f: &Fixture, location: Uuid) -> anyhow::Result<Option<String>> {
    Ok(
        sqlx::query_scalar(
            "SELECT default_branch FROM projects.locations WHERE location_uuid = $1",
        )
        .bind(location)
        .fetch_one(f.handle.pool())
        .await?,
    )
}

fn sha256(text: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(text.as_bytes()))
}

#[tokio::test]
async fn watch_checkouts_records_instruction_files_with_hashes_and_default_branch()
-> anyhow::Result<()> {
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let root = disk.base.join("instructed");
    instructed_checkout(&root)?;
    let location = f.location(&text(&root)).await?;

    record_origins(&f.handle, f.machine).await?;

    let listed: Vec<(String, String, String, i64)> = files(&f, location)
        .await?
        .into_iter()
        .map(|(path, kind, sha, bytes, _)| (path, kind, sha, bytes))
        .collect();
    assert_eq!(
        listed,
        vec![
            (
                ".claude/agents/x.md".into(),
                "agent".into(),
                sha256("agent"),
                5
            ),
            (
                ".claude/rules/a.md".into(),
                "rule".into(),
                sha256("rule"),
                4
            ),
            (
                ".claude/skills/s/SKILL.md".into(),
                "skill".into(),
                sha256("skill"),
                5
            ),
            ("AGENTS.md".into(), "agents_md".into(), sha256("agents"), 6),
            ("CLAUDE.md".into(), "claude_md".into(), sha256("claude"), 6),
        ]
    );
    assert_eq!(default_branch(&f, location).await?.as_deref(), Some("main"));
    Ok(())
}

#[tokio::test]
async fn watch_checkouts_after_one_file_changes_rewrites_only_that_file() -> anyhow::Result<()> {
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let root = disk.base.join("edited");
    instructed_checkout(&root)?;
    let location = f.location(&text(&root)).await?;
    record_origins(&f.handle, f.machine).await?;
    let first = files(&f, location).await?;

    record_origins(&f.handle, f.machine).await?;
    let unchanged = files(&f, location).await?;
    write(&root.join("AGENTS.md"), "agents, edited")?;
    fs::remove_file(root.join(".claude/rules/a.md"))?;
    record_origins(&f.handle, f.machine).await?;
    let after = files(&f, location).await?;

    assert_eq!(unchanged, first, "an unchanged tick writes nothing");
    let row = |rows: &[FileRow], path: &str| rows.iter().find(|row| row.0 == path).cloned();
    let edited = row(&after, "AGENTS.md").ok_or_else(|| anyhow::anyhow!("AGENTS.md kept"))?;
    assert_eq!(edited.2, sha256("agents, edited"));
    assert_eq!(row(&after, "CLAUDE.md"), row(&first, "CLAUDE.md"));
    assert_eq!(row(&after, ".claude/rules/a.md"), None);
    assert_eq!(after.len(), 4);
    Ok(())
}

#[tokio::test]
async fn watch_checkouts_after_origin_head_is_removed_clears_default_branch() -> anyhow::Result<()>
{
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let root = disk.base.join("headless");
    instructed_checkout(&root)?;
    let location = f.location(&text(&root)).await?;
    record_origins(&f.handle, f.machine).await?;

    git(
        &root,
        &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
    )?;
    record_origins(&f.handle, f.machine).await?;

    assert_eq!(default_branch(&f, location).await?, None);
    Ok(())
}

#[tokio::test]
async fn watch_checkouts_on_a_gone_location_keeps_its_record() -> anyhow::Result<()> {
    let f = Fixture::new().await?;
    let disk = Disk::new()?;
    let root = disk.base.join("removed");
    instructed_checkout(&root)?;
    let location = f.location(&text(&root)).await?;
    record_origins(&f.handle, f.machine).await?;
    let before = files(&f, location).await?;

    fs::remove_dir_all(&root)?;
    record_origins(&f.handle, f.machine).await?;

    assert!(gone(&f, location).await?);
    assert_eq!(files(&f, location).await?, before);
    assert_eq!(default_branch(&f, location).await?.as_deref(), Some("main"));
    Ok(())
}
