use super::*;

#[tokio::test]
async fn a_file_whose_name_git_would_unquote_is_recorded_as_itself() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().to_string_lossy().into_owned();
    git(&repo, &["init", "-q", "-b", "main"], None)
        .await
        .ok_or_else(|| anyhow::anyhow!("git init"))?;
    std::fs::write(dir.path().join("a.txt"), "one")?;
    std::fs::write(dir.path().join("\"a.txt\""), "another")?;
    let outside = tempfile::NamedTempFile::new()?;
    std::os::unix::fs::symlink(outside.path(), dir.path().join("linked.txt"))?;
    let tree = Tree::baseline(&repo)
        .await
        .ok_or_else(|| anyhow::anyhow!("baseline"))?;
    let names: Vec<&str> = tree.known.keys().map(String::as_str).collect();
    assert_eq!(names, vec!["\"a.txt\"", "a.txt"]);
    assert_ne!(tree.known["a.txt"], tree.known["\"a.txt\""]);
    Ok(())
}

#[tokio::test]
async fn a_changed_file_that_cannot_be_read_keeps_its_last_known_id() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().to_string_lossy().into_owned();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.email", "t@example.com"],
        &["config", "user.name", "t"],
    ] {
        git(&repo, args, None)
            .await
            .ok_or_else(|| anyhow::anyhow!("{args:?}"))?;
    }
    std::fs::write(dir.path().join("tracked.txt"), "committed")?;
    git(&repo, &["add", "-A"], None)
        .await
        .ok_or_else(|| anyhow::anyhow!("git add"))?;
    std::fs::write(dir.path().join("tracked.txt"), "changed once")?;
    std::fs::write(dir.path().join("new.txt"), "new")?;
    let mut tree = Tree::baseline(&repo)
        .await
        .ok_or_else(|| anyhow::anyhow!("baseline"))?;
    let known = tree.known.clone();
    for name in ["tracked.txt", "new.txt"] {
        std::fs::remove_file(dir.path().join(name))?;
        std::os::unix::fs::symlink("/dev/null", dir.path().join(name))?;
    }
    assert_eq!(tree.observe(&repo).await, Vec::new());
    assert_eq!(tree.known, known);
    Ok(())
}
