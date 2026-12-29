use std::fs;

use super::owned_tests::{copies_of, count_archived, generated};
use super::*;

fn name(path: &Path) -> String {
    path.display().to_string()
}

fn wanted(path: &Path, body: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(name(path), body.to_owned())])
}

fn recorded(path: &Path, text: &str) -> Manifest {
    Manifest::from([(name(path), sha256_hex(text.as_bytes()))])
}

fn only_replaced(reconciled: &Reconciled, path: &Path) -> anyhow::Result<Replaced> {
    anyhow::ensure!(reconciled.conflicts.is_empty(), "{reconciled:?}");
    anyhow::ensure!(reconciled.replaced.len() == 1, "{reconciled:?}");
    reconciled
        .replaced
        .get(&name(path))
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("{} is not in {reconciled:?}", path.display()))
}

#[test]
fn a_recorded_file_changed_since_is_written_again_and_its_text_is_kept() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let file = dir.path().join("main/rules/mike-lessons.md");
    let copy = dir.path().join("worktree/rules/mike-lessons.md");
    let body = generated("lessons");
    let desired = wanted(&file, &body);
    let copies = copies_of(&body, &[&copy]);
    let mut manifest = Manifest::new();
    let mut run = || reconcile_with_copies(&desired, &copies, &mut manifest, &state, true);
    assert_eq!(run(), Reconciled::default());

    let mut kept = BTreeMap::new();
    for changed in [&file, &copy] {
        for note in [&b"first note"[..], b"second note, caf\xe9"] {
            let edited = [body.as_bytes(), note].concat();
            fs::write(changed, &edited)?;
            let replaced = only_replaced(&run(), changed)?;
            assert_eq!(
                (replaced.was, replaced.now),
                (Was::Changed, Now::WrittenAgain)
            );
            assert_eq!(fs::read_to_string(changed)?, body);
            kept.insert(replaced.old_text, edited);
        }
    }
    assert_eq!(kept.len(), 4);
    for (old_text, edited) in kept {
        assert_eq!(fs::read(old_text)?, edited);
    }
    assert_eq!(run(), Reconciled::default());
    Ok(())
}

#[test]
fn a_file_without_the_marker_is_refused_and_unchanged_recorded_or_not() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let file = dir.path().join("skills/deploy/references/restarting.md");
    let text = "# Restarting\n";
    atomic_write(&file, text)?;
    let replacement = wanted(&file, &generated("restarting"));
    let nothing = BTreeMap::new();
    for (mut manifest, desired) in [
        (Manifest::new(), &replacement),
        (recorded(&file, "what mike wrote"), &replacement),
        (recorded(&file, "what mike wrote"), &nothing),
        (recorded(&file, text), &replacement),
        (recorded(&file, text), &nothing),
    ] {
        let before = manifest.clone();
        let reconciled = reconcile(desired, &mut manifest, &state, true);
        let message = &reconciled.conflicts[&name(&file)];
        assert!(message.contains("does not hold mike's marker"), "{message}");
        assert!(reconciled.replaced.is_empty());
        assert_eq!(fs::read_to_string(&file)?, text);
        assert_eq!(manifest, before);
    }
    assert_eq!(count_archived(&state), 0);
    Ok(())
}

#[test]
fn a_first_adopted_worktree_copy_that_differs_is_kept_and_reported() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let same = dir.path().join("same/rules/mike-lessons.md");
    let differs = dir.path().join("differs/rules/mike-lessons.md");
    let (body, edited) = (generated("lessons"), generated("lessons and my note"));
    atomic_write(&same, &body)?;
    atomic_write(&differs, &edited)?;
    let copies = copies_of(&body, &[&same, &differs]);
    let none = BTreeMap::new();

    let blocked = dir.path().join("blocked");
    atomic_write(&blocked.join("retired"), "a file where the archive belongs")?;
    let mut manifest = Manifest::new();
    let refused = reconcile_with_copies(&none, &copies, &mut manifest, &blocked, true);
    assert_eq!(
        refused.conflicts.into_keys().collect::<Vec<_>>(),
        [name(&differs)]
    );
    assert!(refused.replaced.is_empty());
    assert_eq!(fs::read_to_string(&differs)?, edited);
    assert_eq!(manifest, recorded(&same, &body));

    let reconciled = reconcile_with_copies(&none, &copies, &mut manifest, &state, true);
    let replaced = only_replaced(&reconciled, &differs)?;
    assert_eq!(
        (replaced.was, replaced.now),
        (Was::NotRecorded, Now::WrittenAgain)
    );
    assert_eq!(fs::read_to_string(&replaced.old_text)?, edited);
    assert_eq!(count_archived(&state), 1);
    for path in [&same, &differs] {
        assert_eq!(fs::read_to_string(path)?, body);
        assert_eq!(manifest[&name(path)], sha256_hex(body.as_bytes()));
    }
    Ok(())
}

#[test]
fn a_changed_file_whose_copy_cannot_be_written_is_left_alone_and_reported() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    atomic_write(&state.join("retired"), "a file where the archive belongs")?;
    let file = dir.path().join("mike-lessons.md");
    let edited = generated("lessons and my note");
    fs::write(&file, &edited)?;
    for desired in [wanted(&file, &generated("lessons")), BTreeMap::new()] {
        let mut manifest = recorded(&file, "what mike wrote");
        let reconciled = reconcile(&desired, &mut manifest, &state, true);
        let message = &reconciled.conflicts[&name(&file)];
        assert!(message.starts_with("Could not keep a copy of"), "{message}");
        assert!(reconciled.replaced.is_empty());
        assert_eq!(fs::read_to_string(&file)?, edited);
        assert_eq!(manifest, recorded(&file, "what mike wrote"));
    }
    Ok(())
}

#[test]
fn a_changed_file_that_cannot_be_written_again_keeps_its_record_for_the_next_run()
-> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let file = dir.path().join("rules/mike-lessons.md");
    let edited = generated("lessons and my note");
    atomic_write(&file, &edited)?;
    let desired = wanted(&file, &generated("lessons"));
    let mut manifest = recorded(&file, "what mike wrote");
    let rules = dir.path().join("rules");

    fs::set_permissions(&rules, fs::Permissions::from_mode(0o500))?;
    let refused = reconcile(&desired, &mut manifest, &state, true);
    fs::set_permissions(&rules, fs::Permissions::from_mode(0o700))?;
    let message = &refused.conflicts[&name(&file)];
    assert!(message.starts_with("Could not write"), "{message}");
    assert!(refused.replaced.is_empty());
    assert_eq!(fs::read_to_string(&file)?, edited);
    assert_eq!(manifest, recorded(&file, "what mike wrote"));

    let replaced = only_replaced(&reconcile(&desired, &mut manifest, &state, true), &file)?;
    assert_eq!(replaced.was, Was::Changed);
    assert_eq!(fs::read_to_string(&replaced.old_text)?, edited);
    Ok(())
}

#[test]
fn a_changed_file_no_lesson_wants_is_kept_in_the_archive_and_removed() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let file = dir.path().join("mike-lessons.md");
    let edited = generated("lessons and my note");
    fs::write(&file, &edited)?;
    let mut manifest = recorded(&file, "what mike wrote");
    let reconciled = reconcile(&BTreeMap::new(), &mut manifest, &state, true);
    let replaced = only_replaced(&reconciled, &file)?;
    assert_eq!((replaced.was, replaced.now), (Was::Changed, Now::Removed));
    assert_eq!(fs::read_to_string(&replaced.old_text)?, edited);
    assert!(!file.exists());
    assert!(manifest.is_empty());
    Ok(())
}

#[test]
fn a_dry_run_names_the_files_it_would_replace_and_writes_nothing() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let (kept, gone) = (dir.path().join("kept.md"), dir.path().join("gone.md"));
    let edited = generated("lessons and my note");
    let mut manifest = Manifest::new();
    for path in [&kept, &gone] {
        fs::write(path, &edited)?;
        manifest.append(&mut recorded(path, "what mike wrote"));
    }
    let desired = wanted(&kept, &generated("lessons"));

    let dry = reconcile(&desired, &mut manifest.clone(), &state, false);
    assert!(!state.exists());
    for path in [&kept, &gone] {
        assert_eq!(fs::read_to_string(path)?, edited);
    }

    let applied = reconcile(&desired, &mut manifest, &state, true);
    assert_eq!(dry, applied);
    assert_eq!(applied.replaced.len(), 2);
    for replaced in applied.replaced.values() {
        assert_eq!(fs::read_to_string(&replaced.old_text)?, edited);
    }
    Ok(())
}
