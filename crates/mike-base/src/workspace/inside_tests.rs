use std::os::unix::fs::symlink;
use std::path::Path;

use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
}

fn fixture() -> anyhow::Result<Fixture> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("project");
    let outside = dir.path().join("project-other");
    std::fs::create_dir_all(root.join("docs"))?;
    std::fs::create_dir_all(&outside)?;
    std::fs::write(root.join("docs/a.md"), "inside")?;
    std::fs::write(outside.join("b.md"), "outside")?;
    Ok(Fixture {
        _dir: dir,
        root,
        outside,
    })
}

fn wanted(path: &str) -> &Path {
    Path::new(path)
}

#[test]
fn read_link_inside_the_root_gives_the_file_it_names() -> anyhow::Result<()> {
    let at = fixture()?;
    symlink("docs/a.md", at.root.join("a.md"))?;
    symlink("docs", at.root.join("linked"))?;
    for path in ["docs/a.md", "a.md", "linked/a.md", "docs/../docs/a.md"] {
        assert_eq!(read(&at.root, wanted(path), 6)?, b"inside", "{path}");
    }
    let full = at.root.join("docs/a.md");
    assert_eq!(read_text(&at.root, &full, 6)?, "inside");
    Ok(())
}

#[test]
fn read_path_that_leaves_the_root_is_outside() -> anyhow::Result<()> {
    let at = fixture()?;
    symlink(at.outside.join("b.md"), at.root.join("file.md"))?;
    symlink(&at.outside, at.root.join("folder"))?;
    let full = at.outside.join("b.md");
    for path in [
        wanted("file.md"),
        wanted("folder/b.md"),
        wanted("../project-other/b.md"),
        full.as_path(),
    ] {
        let read = read(&at.root, path, 100);
        assert!(
            matches!(read, Err(PathError::Outside { .. })),
            "{path:?}: {read:?}"
        );
    }
    Ok(())
}

#[test]
fn read_what_is_not_a_regular_file_is_refused_without_waiting() -> anyhow::Result<()> {
    let at = fixture()?;
    let pipe = at.root.join("pipe");
    crate::test_support::make_pipe(&pipe)?;
    for path in ["docs", "pipe"] {
        let read = read(&at.root, wanted(path), 100);
        assert!(
            matches!(read, Err(PathError::NotAFile(_))),
            "{path}: {read:?}"
        );
    }
    assert!(matches!(open_regular(&pipe), Err(PathError::NotAFile(_))));
    Ok(())
}

#[test]
fn read_file_over_the_limit_is_too_large_and_an_absent_one_is_missing() -> anyhow::Result<()> {
    let at = fixture()?;
    assert!(matches!(
        read(&at.root, wanted("docs/a.md"), 5),
        Err(PathError::TooLarge { limit: 5, .. })
    ));
    for path in ["docs/none.md", "docs/a.md/none", "none/a.md"] {
        assert!(
            read(&at.root, wanted(path), 5).is_err_and(|error| error.is_missing()),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn overwrite_replaces_a_file_and_never_writes_through_a_link() -> anyhow::Result<()> {
    let at = fixture()?;
    overwrite(&at.root, wanted("docs/a.md"), b"new")?;
    assert_eq!(std::fs::read(at.root.join("docs/a.md"))?, b"new");
    symlink("docs/a.md", at.root.join("inner"))?;
    symlink(at.outside.join("b.md"), at.root.join("outer"))?;
    symlink(&at.outside, at.root.join("folder"))?;
    for path in ["inner", "outer"] {
        let written = overwrite(&at.root, wanted(path), b"changed");
        assert!(matches!(written, Err(PathError::Link(_))), "{written:?}");
    }
    let written = overwrite(&at.root, wanted("folder/b.md"), b"changed");
    assert!(
        matches!(written, Err(PathError::Outside { .. })),
        "{written:?}"
    );
    assert_eq!(std::fs::read(at.root.join("docs/a.md"))?, b"new");
    assert_eq!(std::fs::read(at.outside.join("b.md"))?, b"outside");
    Ok(())
}

#[test]
fn writable_folder_yet_to_be_made_is_judged_by_the_one_above_it() -> anyhow::Result<()> {
    let at = fixture()?;
    symlink(&at.outside, at.root.join("folder"))?;
    symlink("nowhere", at.root.join("dangling"))?;
    let base = std::fs::canonicalize(&at.root)?;
    assert_eq!(
        writable(&at.root, wanted("docs/new/deep/c.md"))?,
        base.join("docs/new/deep/c.md")
    );
    assert!(matches!(
        writable(&at.root, wanted("folder/new/c.md")),
        Err(PathError::Outside { .. })
    ));
    assert!(writable(&at.root, wanted("dangling/c.md")).is_err());
    Ok(())
}

#[test]
fn open_lock_keeps_what_the_file_holds_and_makes_nothing_through_a_link() -> anyhow::Result<()> {
    let at = fixture()?;
    let elsewhere = at.outside.join("made.lock");
    symlink(&elsewhere, at.root.join("linked.lock"))?;
    let opened = open_lock(&at.root, wanted("linked.lock"));
    assert!(matches!(opened, Err(PathError::Link(_))), "{opened:?}");
    assert!(!elsewhere.exists());
    drop(open_lock(&at.root, wanted("new.lock"))?);
    drop(open_lock(&at.root, wanted("docs/a.md"))?);
    assert_eq!(std::fs::read(at.root.join("new.lock"))?, b"");
    assert_eq!(std::fs::read(at.root.join("docs/a.md"))?, b"inside");
    Ok(())
}

#[test]
fn read_without_a_boundary_follows_a_link_and_with_one_does_not() -> anyhow::Result<()> {
    let at = fixture()?;
    let link = at.root.join("b.md");
    symlink(at.outside.join("b.md"), &link)?;
    assert_eq!(read_within(None, &link, 100)?, b"outside");
    assert!(stays_within(None, &link));
    assert!(read_within(Some(&at.root), &link, 100).is_err());
    assert!(!stays_within(Some(&at.root), &link));
    Ok(())
}

fn git(folder: &Path, args: &[&str]) -> anyhow::Result<()> {
    let done = std::process::Command::new("git")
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

fn read_through_links(at: &Fixture, path: &str) -> Result<Vec<u8>, PathError> {
    read_within(Some(&at.root), &at.root.join(path), 100)
}

#[test]
fn read_within_follows_a_link_placed_on_this_machine_and_none_the_repository_brought()
-> anyhow::Result<()> {
    let at = fixture()?;
    let nested = at.root.join("nested");
    std::fs::create_dir(&nested)?;
    for name in ["placed", "brought", "nested/brought"] {
        symlink(&at.outside, at.root.join(name))?;
    }
    symlink(at.outside.join("b.md"), at.root.join("file.md"))?;
    symlink("brought", at.root.join("to-brought"))?;
    symlink("placed", at.root.join("to-placed"))?;
    assert!(read_through_links(&at, "placed/b.md").is_err(), "no git");
    for folder in [&nested, &at.root] {
        git(folder, &["init", "-q"])?;
    }
    git(&nested, &["add", "brought"])?;
    git(&at.root, &["add", "brought"])?;
    std::fs::write(at.root.join(".gitignore"), "placed\n")?;

    for path in ["placed/b.md", "file.md", "to-placed/b.md"] {
        assert_eq!(read_through_links(&at, path)?, b"outside", "{path}");
        let strict = read(&at.root, wanted(path), 100);
        assert!(matches!(strict, Err(PathError::Outside { .. })), "{path}");
    }
    for path in [
        "brought/b.md",
        "nested/brought/b.md",
        "to-brought/b.md",
        "../project-other/b.md",
    ] {
        let refused = read_through_links(&at, path);
        assert!(
            matches!(refused, Err(PathError::Outside { .. })),
            "{path}: {refused:?}"
        );
    }
    Ok(())
}

#[test]
fn read_within_stays_in_the_folder_a_placed_link_names() -> anyhow::Result<()> {
    let at = fixture()?;
    git(&at.root, &["init", "-q"])?;
    let further = at.outside.with_file_name("further.md");
    std::fs::write(&further, "further")?;
    symlink(&further, at.outside.join("c.md"))?;
    symlink(&at.outside, at.root.join("placed"))?;
    for path in ["placed/c.md", "placed/../further.md"] {
        let refused = read_through_links(&at, path);
        assert!(
            matches!(refused, Err(PathError::Outside { .. })),
            "{path}: {refused:?}"
        );
    }
    let held = holder(&at.root, &at.root.join("placed"))?;
    assert_eq!(held.folder, at.outside.canonicalize()?);
    Ok(())
}

#[test]
fn read_within_follows_a_placed_link_when_the_path_reaches_the_root_through_another_link()
-> anyhow::Result<()> {
    let at = fixture()?;
    git(&at.root, &["init", "-q"])?;
    for name in ["placed", "brought"] {
        symlink(&at.outside, at.root.join(name))?;
    }
    git(&at.root, &["add", "brought"])?;
    let elsewhere = tempfile::tempdir()?;
    let alias = elsewhere.path().join("alias");
    symlink(&at.root, &alias)?;
    let real = at.root.canonicalize()?;

    let placed = read_within(Some(&real), &alias.join("placed/b.md"), 100)?;
    assert_eq!(placed, b"outside");
    let brought = read_within(Some(&real), &alias.join("brought/b.md"), 100);
    assert!(
        matches!(brought, Err(PathError::Outside { .. })),
        "{brought:?}"
    );
    Ok(())
}
