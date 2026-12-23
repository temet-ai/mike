use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use super::repo;
use crate::change_record::watch::checkout::torn_down;
use crate::change_record::watch::git::STORE_LIMIT;
use crate::change_record::watch::notifications::{Places, Signal, classify};
use crate::change_record::watch::skip::is_build_output;
use crate::change_record::watch::supervisor::{is_temporary, repository_root};
use crate::change_record::watch::tree::{DeltaKind, FileDelta, KnownTree};

#[tokio::test]
async fn a_folder_with_nothing_tracked_does_not_put_its_enclosing_repo_under_watch()
-> anyhow::Result<()> {
    let umbrella = repo().await?;
    umbrella.write("mine/home/photo.png", "pixels")?;
    let mine = umbrella.git.absolute("mine").to_string_lossy().into_owned();
    let src = umbrella.git.absolute("src").to_string_lossy().into_owned();
    assert_eq!(repository_root(&mine).await, None);
    assert_eq!(repository_root(&src).await, Some(umbrella.root.clone()));
    assert_eq!(
        repository_root(&umbrella.root).await,
        Some(umbrella.root.clone())
    );
    Ok(())
}

#[tokio::test]
async fn the_full_check_skips_build_output_that_no_gitignore_names() -> anyhow::Result<()> {
    let repo = repo().await?;
    let mut tree = KnownTree::baseline(&repo.git).await?;
    for path in [
        ".target-dev/debug/libx.rlib",
        "web/dist/app.js",
        "tool/.venv/lib/site.py",
        "py/__pycache__/m.pyc",
        "crate/target/debug/bin",
        "src/new.txt",
    ] {
        repo.write(path, "x")?;
    }
    let deltas = tree.backstop(&repo.git).await?;
    let paths: Vec<&str> = deltas.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(paths, vec!["src/new.txt"]);
    Ok(())
}

#[tokio::test]
async fn an_untracked_file_left_alone_is_not_hashed_again() -> anyhow::Result<()> {
    let repo = repo().await?;
    let old = SystemTime::now() - Duration::from_secs(3600);
    let set_time = |at: SystemTime| -> anyhow::Result<()> {
        std::fs::File::options()
            .write(true)
            .open(repo.git.absolute("notes.txt"))?
            .set_modified(at)?;
        Ok(())
    };
    repo.write("notes.txt", "aaaa")?;
    set_time(old)?;
    let mut tree = KnownTree::baseline(&repo.git).await?;
    repo.write("notes.txt", "bbbb")?;
    set_time(old)?;
    assert!(
        tree.backstop(&repo.git).await?.is_empty(),
        "same size and time: the cached hash stands"
    );
    set_time(old + Duration::from_secs(60))?;
    let deltas = tree.backstop(&repo.git).await?;
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0].change, DeltaKind::Modified);
    Ok(())
}

#[tokio::test]
async fn a_file_over_the_store_limit_is_hashed_but_not_written_to_the_repo() -> anyhow::Result<()> {
    let repo = repo().await?;
    let big = "x".repeat(usize::try_from(STORE_LIMIT)? + 1);
    repo.write("big.bin", &big)?;
    repo.write("small.txt", "small")?;
    let hashed = repo
        .git
        .hash_paths(&["big.bin".to_string(), "small.txt".to_string()])
        .await?;
    assert_eq!(hashed.len(), 2);
    for (path, sha) in hashed {
        let stored = repo.git.run(&["cat-file", "-e", &sha]).await.is_ok();
        assert_eq!(stored, path == "small.txt", "{path} stored={stored}");
    }
    Ok(())
}

#[tokio::test]
async fn a_changed_gitignore_lets_a_path_it_ignored_be_recorded() -> anyhow::Result<()> {
    let repo = repo().await?;
    repo.write(".gitignore", "target/\nnode_modules/\n*.log\n")?;
    repo.git(&["commit", "-qam", "ignore logs"]).await?;
    let mut tree = KnownTree::baseline(&repo.git).await?;
    repo.write("run.log", "one")?;
    let log: BTreeSet<String> = ["run.log".to_string()].into();
    assert!(tree.observe_paths(&repo.git, &log).await?.deltas.is_empty());
    repo.write(".gitignore", "target/\n")?;
    let both: BTreeSet<String> = [".gitignore".to_string(), "run.log".to_string()].into();
    let deltas = tree.observe_paths(&repo.git, &both).await?.deltas;
    assert!(deltas.iter().any(|d| d.path == "run.log"), "{deltas:?}");
    Ok(())
}

#[tokio::test]
async fn deletions_from_a_checkout_being_removed_are_a_teardown() -> anyhow::Result<()> {
    let repo = repo().await?;
    let gone = vec![FileDelta {
        path: "src/a.txt".into(),
        change: DeltaKind::Deleted,
        before_sha: Some("abc".into()),
        after_sha: None,
    }];
    let wait = Duration::from_millis(10);
    assert!(
        !torn_down(&repo.root, &gone, wait).await,
        "the checkout is still there"
    );
    std::fs::remove_dir_all(repo.git.absolute(".git"))?;
    assert!(torn_down(&repo.root, &gone, wait).await);
    assert!(
        !torn_down(&repo.root, &[], wait).await,
        "no deletion, no teardown"
    );
    Ok(())
}

#[test]
fn session_folders_in_temporary_places_are_not_watched() {
    assert!(is_temporary(
        "/home/u/.claude/.cache/tmp/claude-1000/p/abc/scratchpad/evals/instr-with"
    ));
    assert!(is_temporary("/tmp/x/repo"));
    assert!(!is_temporary(
        "/mnt/data/projects/temet/temet-proxy/.claude/worktrees/fix"
    ));
}

#[test]
fn build_output_paths_are_never_signalled() {
    let places = Places {
        root: PathBuf::from("/r"),
        git_dir: PathBuf::from("/r/.git"),
        common_dir: PathBuf::from("/r/.git"),
    };
    assert_eq!(classify(&places, &PathBuf::from("/r/target/debug/x")), None);
    assert_eq!(
        classify(&places, &PathBuf::from("/r/a/node_modules/p/i.js")),
        None
    );
    assert_eq!(
        classify(&places, &PathBuf::from("/r/src/targets.rs")),
        Some(Signal::Path("src/targets.rs".into()))
    );
    assert!(is_build_output(".target-mbx/x"));
    assert!(!is_build_output("src/distance.rs"));
}

#[tokio::test]
async fn hashing_a_link_that_leads_outside_gives_no_id_and_stores_nothing() -> anyhow::Result<()> {
    let repo = repo().await?;
    let outside = tempfile::tempdir()?;
    std::fs::write(outside.path().join("other.txt"), "not this project's")?;
    for (target, link) in [
        (outside.path().join("other.txt"), "file.txt"),
        (outside.path().to_path_buf(), "folder"),
        ("src/a.txt".into(), "own.txt"),
    ] {
        std::os::unix::fs::symlink(target, repo.git.absolute(link))?;
    }
    let paths = ["file.txt", "folder/other.txt", "own.txt", "src"].map(str::to_string);
    let hashed = repo.git.hash_paths(&paths).await?;
    let names: Vec<&str> = hashed.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(names, vec!["own.txt"]);
    Ok(())
}

#[tokio::test]
async fn hashing_a_name_git_would_unquote_gives_the_id_git_records_for_that_file()
-> anyhow::Result<()> {
    let repo = repo().await?;
    repo.write(".gitattributes", "*.txt text eol=lf\n")?;
    let paths = [
        "\"src/a.txt\"",
        "\"plain.txt",
        "two\nsrc/a.txt",
        "odd.txt\r",
        "\"back\\slash\\n.txt",
        "back\\slash\n.txt",
        "ordinary.txt",
    ]
    .map(str::to_string);
    for path in &paths {
        repo.write(path, &format!("{path:?}\r\nline\r\n"))?;
    }
    let mut hashed = repo.git.hash_paths(&paths).await?;
    repo.git(&["add", "-A"]).await?;
    let raw = repo.git.run(&["ls-files", "-s", "-z"]).await?;
    let index = crate::launch::fleet::watch::parse_index(&raw);
    let mut expected: Vec<(String, String)> = paths
        .iter()
        .filter_map(|path| Some((path.clone(), index.get(path)?.clone())))
        .collect();
    hashed.sort();
    expected.sort();
    assert_eq!(expected.len(), paths.len());
    assert_eq!(hashed, expected);
    Ok(())
}

#[tokio::test]
async fn a_new_folders_links_are_left_out_like_a_changed_link() -> anyhow::Result<()> {
    let repo = repo().await?;
    let mut tree = KnownTree::baseline(&repo.git).await?;
    repo.write("new/a.txt", "new")?;
    std::os::unix::fs::symlink("../src/a.txt", repo.git.absolute("new/link.txt"))?;
    let folder: BTreeSet<String> = ["new".to_string()].into();
    let deltas = tree.observe_paths(&repo.git, &folder).await?.deltas;
    let paths: Vec<&str> = deltas.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(paths, vec!["new/a.txt"]);
    Ok(())
}
