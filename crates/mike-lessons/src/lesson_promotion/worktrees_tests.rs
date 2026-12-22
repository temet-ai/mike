use super::*;

struct Repository {
    _dir: tempfile::TempDir,
    root: PathBuf,
    main: PathBuf,
}

impl Repository {
    fn new() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let main = root.join("main");
        fs::create_dir_all(main.join(".git/worktrees"))?;
        Ok(Self {
            _dir: dir,
            root,
            main,
        })
    }

    fn register(&self, name: &str, git_file: &str) -> anyhow::Result<PathBuf> {
        let entry = self.main.join(".git/worktrees").join(name);
        fs::create_dir_all(&entry)?;
        fs::write(entry.join("commondir"), "../..\n")?;
        fs::write(entry.join("gitdir"), format!("{git_file}\n"))?;
        Ok(entry)
    }

    fn worktree(&self, name: &str) -> anyhow::Result<PathBuf> {
        let worktree = self.root.join(name);
        let git_file = worktree.join(".git");
        let entry = self.register(name, &git_file.display().to_string())?;
        fs::create_dir_all(&worktree)?;
        fs::write(&git_file, format!("gitdir: {}\n", entry.display()))?;
        Ok(worktree)
    }
}

#[test]
fn linked_worktrees_are_every_live_place_of_the_repository_but_the_checkout_itself()
-> anyhow::Result<()> {
    let repository = Repository::new()?;
    let first = repository.worktree("wt-a")?;
    let second = repository.worktree("wt-b")?;
    repository.register("wt-b", "../../../../wt-b/.git")?;
    let deleted = repository.root.join("deleted/.git");
    repository.register("deleted", &deleted.display().to_string())?;
    let reused = repository.worktree("reused")?;
    fs::remove_file(reused.join(".git"))?;
    fs::create_dir_all(reused.join(".git"))?;

    assert_eq!(
        linked_worktrees(&repository.main),
        BTreeSet::from([first.clone(), second.clone()])
    );
    assert_eq!(
        linked_worktrees(&first),
        BTreeSet::from([repository.main.clone(), second])
    );
    assert!(linked_worktrees(&reused).is_empty());
    assert!(linked_worktrees(&repository.root).is_empty());
    Ok(())
}

#[test]
fn a_worktree_that_is_another_projects_checkout_keeps_that_projects_file() -> anyhow::Result<()> {
    let repository = Repository::new()?;
    let shared = repository.worktree("wt-a")?;
    let other_project = repository.worktree("wt-b")?;
    let main = &repository.main;
    let standing = BTreeMap::from([
        (main.join(STANDING_FILE), "main".to_owned()),
        (other_project.join(STANDING_FILE), "other".to_owned()),
    ]);
    let checkouts = BTreeMap::from([
        (main.join(STANDING_FILE), main.clone()),
        (other_project.join(STANDING_FILE), other_project.clone()),
    ]);
    let copies = standing_copies(&standing, &checkouts);
    let found: Vec<(&PathBuf, &str)> = copies
        .iter()
        .map(|(path, copy)| (path, copy.body.as_str()))
        .collect();
    assert_eq!(found, vec![(&shared.join(STANDING_FILE), "main")]);
    assert_eq!(copies[&shared.join(STANDING_FILE)].checkout, *main);
    Ok(())
}
