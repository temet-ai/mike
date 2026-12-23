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
