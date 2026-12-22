use super::{UNDER_CHECKOUT, fingerprint, folder, folder_above, read};

#[tokio::test]
async fn read_finds_every_migration_file_of_this_checkout() -> anyhow::Result<()> {
    let files = std::fs::read_dir(folder()?)?.count();
    assert!(files > 0);
    assert_eq!(read().await?.iter().count(), files);
    Ok(())
}

#[test]
fn folder_above_a_nested_worktree_is_the_worktrees_own() -> anyhow::Result<()> {
    let outer = tempfile::tempdir()?;
    let worktree = outer.path().join(".claude/worktrees/issue-1");
    std::fs::create_dir_all(outer.path().join(UNDER_CHECKOUT))?;
    std::fs::create_dir_all(worktree.join(UNDER_CHECKOUT))?;
    let binary = worktree.join("target/debug/mike");
    assert_eq!(folder_above(&binary), Some(worktree.join(UNDER_CHECKOUT)));
    Ok(())
}

#[test]
fn fingerprint_changes_when_a_migration_is_added_or_rewritten() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    std::fs::write(folder.path().join("1_a.sql"), "select 1;")?;
    let first = fingerprint(folder.path())?;
    assert_eq!(first, fingerprint(folder.path())?);
    std::fs::write(folder.path().join("2_b.sql"), "select 2;")?;
    let added = fingerprint(folder.path())?;
    assert_ne!(first, added);
    std::fs::write(folder.path().join("2_b.sql"), "select 22;")?;
    assert_ne!(added, fingerprint(folder.path())?);
    Ok(())
}
