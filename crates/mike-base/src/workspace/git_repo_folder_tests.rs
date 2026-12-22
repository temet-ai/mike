use std::path::{Path, PathBuf};

use super::{KnownFolder, RepositoryFolder, project_of_same_folder, repository_folder};
use crate::store::persistence::test_support::write_repository;

struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn new() -> anyhow::Result<Self> {
        Ok(Self {
            dir: tempfile::tempdir_in("/var/tmp")?,
        })
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn folder(&self, relative: &str) -> anyhow::Result<PathBuf> {
        let path = self.at(relative);
        std::fs::create_dir_all(&path)?;
        Ok(path)
    }

    fn repository(&self, relative: &str, name: &str) -> anyhow::Result<()> {
        let origin = format!("https://example.com/made-up/{name}");
        write_repository(&self.at(relative), Some(&origin))?;
        Ok(())
    }

    fn worktree(&self, relative: &str, main: &str) -> anyhow::Result<()> {
        let folder = self.folder(relative)?;
        let git = self.at(main).join(".git");
        std::fs::write(folder.join(".git"), format!("gitdir: {}\n", git.display()))?;
        Ok(())
    }
}

fn origins(names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|name| format!("example.com/made-up/{name}"))
        .collect()
}

#[test]
fn repository_folder_from_the_folder_or_a_plain_subfolder_is_the_nearest_one() -> anyhow::Result<()>
{
    let tree = Tree::new()?;
    for name in [
        "atlas/web",
        "atlas/api",
        "atlas/tools/lint",
        "atlas/tools/fmt",
    ] {
        tree.repository(name, name.rsplit('/').next().unwrap_or(name))?;
    }
    let atlas = RepositoryFolder {
        root: tree.at("atlas"),
        origins: origins(&["api", "web"]),
    };
    let tools = RepositoryFolder {
        root: tree.at("atlas/tools"),
        origins: origins(&["fmt", "lint"]),
    };

    assert_eq!(
        repository_folder(&tree.at("atlas"), None).as_ref(),
        Some(&atlas)
    );
    assert_eq!(
        repository_folder(&tree.folder("atlas/notes/week-1")?, None),
        Some(atlas)
    );
    assert_eq!(
        repository_folder(&tree.at("atlas/tools"), None),
        Some(tools)
    );
    Ok(())
}

#[test]
fn repository_folder_inside_a_repository_is_none() -> anyhow::Result<()> {
    let tree = Tree::new()?;
    write_repository(&tree.at("atlas"), None)?;
    for name in ["api", "web"] {
        tree.repository(&format!("atlas/vendor/{name}"), name)?;
    }

    assert_eq!(repository_folder(&tree.at("atlas/vendor"), None), None);
    assert_eq!(repository_folder(&tree.at("atlas/vendor/api"), None), None);
    Ok(())
}

#[test]
fn repository_folder_with_checkouts_of_one_repository_is_none() -> anyhow::Result<()> {
    let tree = Tree::new()?;
    tree.repository("lone/api", "api")?;
    tree.repository("lone/api-clone", "api")?;
    tree.worktree("lone/api-fix", "lone/api")?;
    write_repository(&tree.at("plain/api"), None)?;
    tree.worktree("plain/api-fix", "plain/api")?;
    tree.folder("plain/web")?;

    assert_eq!(repository_folder(&tree.at("lone"), None), None);
    assert_eq!(repository_folder(&tree.at("plain"), None), None);
    Ok(())
}

#[test]
fn repository_folder_counts_repositories_without_an_origin() -> anyhow::Result<()> {
    let tree = Tree::new()?;
    write_repository(&tree.at("atlas/drafts"), None)?;
    tree.repository("atlas/api", "api")?;

    assert_eq!(
        repository_folder(&tree.at("atlas"), None),
        Some(RepositoryFolder {
            root: tree.at("atlas"),
            origins: origins(&["api"]),
        })
    );
    Ok(())
}

#[test]
fn repository_folder_at_a_home_folder_or_looking_past_it_is_none() -> anyhow::Result<()> {
    let tree = Tree::new()?;
    for name in [
        "people/ana/api",
        "people/ana/web",
        "people/docs",
        "people/site",
    ] {
        tree.repository(name, name.rsplit('/').next().unwrap_or(name))?;
    }
    let home = tree.at("people/ana");
    let notes = tree.folder("people/ana/notes")?;

    assert_eq!(repository_folder(&home, Some(&home)), None);
    assert_eq!(repository_folder(&notes, Some(&home)), None);
    assert!(repository_folder(&home, None).is_some());
    Ok(())
}

#[test]
fn repository_folder_in_a_scratch_folder_or_one_that_is_gone_is_none() -> anyhow::Result<()> {
    let tree = Tree::new()?;
    for name in ["api", "web"] {
        tree.repository(&format!("atlas/{name}"), name)?;
        tree.repository(&format!("atlas/.cache/{name}"), name)?;
    }

    assert_eq!(repository_folder(&tree.at("atlas/.cache"), None), None);
    assert_eq!(repository_folder(&tree.at("atlas/gone"), None), None);
    assert_eq!(repository_folder(Path::new("atlas"), None), None);
    Ok(())
}

#[test]
fn project_of_same_folder_needs_two_shared_repositories_and_half_of_them_all() {
    let known = |project_id, names: &[&str]| KnownFolder {
        project_id,
        origins: origins(names),
    };
    let here = origins(&["api", "web", "docs"]);

    let cases = [
        (vec![known(7, &["docs", "web", "api"])], Some(7)),
        (vec![known(7, &["api", "web"])], Some(7)),
        (vec![known(7, &["api"])], None),
        (vec![known(7, &["api", "a", "b"])], None),
        (vec![known(7, &["api", "web", "a", "b", "c"])], None),
        (
            vec![known(7, &["api", "web"]), known(8, &["api", "web", "docs"])],
            Some(8),
        ),
        (
            vec![known(9, &["api", "web"]), known(7, &["api", "docs"])],
            Some(7),
        ),
        (vec![], None),
    ];
    for (known, expected) in cases {
        assert_eq!(project_of_same_folder(&here, &known), expected, "{known:?}");
    }
}
