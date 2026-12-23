use std::path::Path;
use std::time::{Duration, SystemTime};

use super::find_worklogs;

fn write_worklog(root: &Path, relative: &str, age: Duration) -> std::io::Result<()> {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, relative)?;
    let file = std::fs::File::options().write(true).open(&path)?;
    file.set_modified(SystemTime::now() - age)
}

#[test]
fn find_worklogs_reads_threads_that_exist_only_in_a_worktree() -> std::io::Result<()> {
    let repo = tempfile::tempdir()?;
    write_worklog(
        repo.path(),
        "artifacts/threads/deploy/worklog.md",
        Duration::from_secs(60),
    )?;
    write_worklog(
        repo.path(),
        ".claude/worktrees/design/artifacts/threads/design/worklog.md",
        Duration::from_secs(60),
    )?;

    let mut slugs: Vec<String> = find_worklogs(repo.path())
        .into_iter()
        .map(|file| file.slug)
        .collect();
    slugs.sort();

    assert_eq!(slugs, vec!["deploy".to_owned(), "design".to_owned()]);
    Ok(())
}

#[test]
fn find_worklogs_keeps_the_most_recently_changed_copy_of_a_thread() -> std::io::Result<()> {
    let repo = tempfile::tempdir()?;
    write_worklog(
        repo.path(),
        "artifacts/threads/design/worklog.md",
        Duration::from_secs(3600),
    )?;
    write_worklog(
        repo.path(),
        ".claude/worktrees/a/artifacts/threads/design/worklog.md",
        Duration::from_secs(1800),
    )?;
    write_worklog(
        repo.path(),
        ".claude/worktrees/b/artifacts/threads/design/worklog.md",
        Duration::from_secs(60),
    )?;

    let files = find_worklogs(repo.path());

    assert_eq!(files.len(), 1);
    assert!(
        files[0]
            .path
            .ends_with(".claude/worktrees/b/artifacts/threads/design/worklog.md")
    );
    Ok(())
}

#[test]
fn find_worklogs_returns_nothing_for_a_folder_without_threads() -> std::io::Result<()> {
    let repo = tempfile::tempdir()?;

    assert!(find_worklogs(repo.path()).is_empty());
    Ok(())
}

#[test]
fn find_worklogs_leaves_out_what_leads_outside_the_repository() -> std::io::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let (repo, other) = (dir.path().join("repo"), dir.path().join("other"));
    let age = Duration::from_secs(60);
    write_worklog(&repo, "artifacts/threads/own/worklog.md", age)?;
    write_worklog(&other, "artifacts/threads/far/worklog.md", age)?;
    std::fs::create_dir_all(repo.join(".claude/worktrees"))?;
    std::fs::create_dir_all(repo.join("artifacts/threads/file"))?;
    let far = other.join("artifacts/threads/far");
    symlink(&other, repo.join(".claude/worktrees/linked"))?;
    symlink(&far, repo.join("artifacts/threads/folder"))?;
    symlink(
        far.join("worklog.md"),
        repo.join("artifacts/threads/file/worklog.md"),
    )?;
    symlink("own", repo.join("artifacts/threads/renamed"))?;
    let slugs: Vec<String> = find_worklogs(&repo)
        .into_iter()
        .map(|file| file.slug)
        .collect();
    assert_eq!(slugs, vec!["own", "renamed"]);
    Ok(())
}
