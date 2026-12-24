use super::*;

#[tokio::test]
async fn gate_log_that_is_a_link_is_not_written_through() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let slot = dir.path().join("slot");
    let log = slot.join(OUTPUT_FILE);
    let outside = dir.path().join("outside.txt");
    std::fs::create_dir_all(slot.join(".claude/worktrees"))?;
    std::fs::write(&outside, "kept")?;

    write_log("fleet-x", &slot, &log, "first, longer").await;
    write_log("fleet-x", &slot, &log, "second").await;
    assert_eq!(std::fs::read_to_string(&log)?, "second");

    std::fs::remove_file(&log)?;
    std::os::unix::fs::symlink(&outside, &log)?;
    write_log("fleet-x", &slot, &log, "third").await;
    assert_eq!(std::fs::read_to_string(&outside)?, "kept");
    Ok(())
}

#[tokio::test]
async fn a_lock_that_is_a_link_is_refused_and_makes_no_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let made = dir.path().join("made");
    let repo = dir.path().join("repo");
    let slots = repo.join(".claude/worktrees");
    std::fs::create_dir_all(&slots)?;
    std::os::unix::fs::symlink(&made, slots.join("mike-gate.lock"))?;
    let repo = repo.to_string_lossy();
    assert!(lock(&repo, &["mike-gate".to_string()]).await.is_err());
    assert!(!made.exists());
    assert!(lock(&repo, &["mike-gate-2".to_string()]).await.is_ok());
    Ok(())
}
