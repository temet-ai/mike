use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use uuid::Uuid;

use super::scan_test_support::{durable_tempdir, live_documents, register, write};
use super::sync::{ScanMemo, scan_machine};
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

pub(super) fn git(folder: &Path, args: &[&str]) -> anyhow::Result<()> {
    let done = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()?;
    anyhow::ensure!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    Ok(())
}

#[tokio::test]
async fn scan_machine_indexes_links_placed_on_the_machine_and_none_the_repository_brought()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    seed_project(handle.pool(), "/test/scan-linked").await?;
    let (home, repo, other) = (durable_tempdir()?, durable_tempdir()?, durable_tempdir()?);
    let machine = Uuid::new_v4();
    register(&handle, "/test/scan-linked", machine, repo.path()).await?;
    git(repo.path(), &["init", "-q"])?;
    write(
        &repo.path().join(".mike/knowledge.json"),
        r#"{"version":1,"sources":[
            {"name":"artifacts","path":"artifacts"},
            {"name":"brought","path":"brought"}]}"#,
    )?;
    write(&other.path().join("plans/one.md"), "a plan")?;
    write(&other.path().join("shared/SKILL.md"), "a shared skill")?;
    symlink(other.path(), repo.path().join("artifacts"))?;
    symlink(other.path(), repo.path().join("brought"))?;
    let skills = repo.path().join(".claude/skills");
    std::fs::create_dir_all(&skills)?;
    symlink(other.path().join("shared"), skills.join("placed"))?;
    symlink(other.path().join("shared"), skills.join("brought"))?;
    git(repo.path(), &["add", "brought", ".claude/skills/brought"])?;

    let mut memo = ScanMemo::default();
    let first = scan_machine(&handle, machine, home.path(), &mut memo).await?;
    assert_eq!(first.failed, 0);
    assert_eq!(
        live_documents(&handle, "artifacts").await?,
        vec!["plans/one.md".to_owned(), "shared/SKILL.md".to_owned()]
    );
    assert_eq!(
        live_documents(&handle, "skills").await?,
        vec!["placed/SKILL.md".to_owned()]
    );
    assert!(live_documents(&handle, "brought").await?.is_empty());
    db.cleanup().await?;
    Ok(())
}
