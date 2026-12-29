use std::fs;

use super::super::worktrees::common_dir;
use super::*;

pub(super) fn generated(text: &str) -> String {
    format!("{MARKER}\n{text}\n")
}

pub(super) fn count_archived(state: &Path) -> usize {
    fs::read_dir(state.join("retired")).map_or(0, |entries| entries.count())
}

#[test]
fn a_conflict_preserves_siblings_and_retirement_preserves_manual_edits() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let mut paths: Vec<PathBuf> = Vec::new();
    for client in ["codex", "claude"] {
        for leaf in ["SKILL.md", "references/memory.md"] {
            paths.push(dir.path().join(client).join(leaf));
        }
    }
    let desired: BTreeMap<String, String> = paths
        .iter()
        .map(|path| (path.display().to_string(), generated("lessons")))
        .collect();
    let mut manifest = Manifest::new();
    assert_eq!(
        reconcile(&desired, &mut manifest, &state, true),
        Reconciled::default()
    );
    fs::write(&paths[1], "my edited memory")?;
    let conflicts = reconcile(&desired, &mut manifest, &state, true).conflicts;
    assert!(conflicts.contains_key(&paths[1].display().to_string()));
    assert!(paths.iter().all(|path| path.exists()));
    let retired = reconcile(&BTreeMap::new(), &mut manifest, &state, true).conflicts;
    assert!(retired.contains_key(&paths[1].display().to_string()));
    assert_eq!(fs::read_to_string(&paths[1])?, "my edited memory");
    assert!(
        paths
            .iter()
            .enumerate()
            .all(|(index, path)| index == 1 || !path.exists())
    );
    assert_eq!(count_archived(&state), 3);
    Ok(())
}

#[test]
fn a_retired_file_takes_its_emptied_skill_directory_with_it() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let skill = dir.path().join("skills/tool-old/SKILL.md");
    let body = generated("lessons");
    atomic_write(&skill, &body)?;
    let mut manifest = Manifest::from([(skill.display().to_string(), sha256_hex(body.as_bytes()))]);
    let reconciled = reconcile(
        &BTreeMap::new(),
        &mut manifest,
        &dir.path().join("state"),
        true,
    );
    assert_eq!(reconciled, Reconciled::default());
    assert!(!skill.parent().is_some_and(Path::exists));
    assert!(manifest.is_empty());
    Ok(())
}

#[test]
fn a_dry_run_changes_no_file_but_still_reports_conflicts() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let fresh = dir.path().join("fresh.md");
    let foreign = dir.path().join("foreign.md");
    fs::write(&foreign, "mine")?;
    let desired = BTreeMap::from([
        (fresh.display().to_string(), "generated".to_owned()),
        (foreign.display().to_string(), "generated".to_owned()),
    ]);
    let conflicts = reconcile(&desired, &mut Manifest::new(), &state, false).conflicts;
    assert!(!fresh.exists());
    assert_eq!(fs::read_to_string(&foreign)?, "mine");
    assert_eq!(conflicts.len(), 1);
    assert!(!state.exists());
    Ok(())
}

#[test]
fn a_foreign_file_with_the_same_text_is_adopted_and_a_different_one_is_a_conflict()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let same = dir.path().join("same.md");
    let different = dir.path().join("different.md");
    fs::write(&same, "body")?;
    fs::write(&different, "other")?;
    let mut manifest = Manifest::new();
    assert_eq!(
        write_owned(&same, "body", &mut manifest, dir.path(), true),
        Ok(None)
    );
    assert_eq!(manifest[&same.display().to_string()], sha256_hex(b"body"));
    assert!(write_owned(&different, "body", &mut manifest, dir.path(), true).is_err());
    assert_eq!(fs::read_to_string(&different)?, "other");
    Ok(())
}

#[test]
fn an_unrecorded_file_of_mikes_own_is_rewritten_and_its_old_text_is_kept() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let skill = dir.path().join("skills/migrations/SKILL.md");
    let foreign = dir.path().join("skills/mine/SKILL.md");
    let old = format!("---\nname: migrations\n---\n{MARKER}\nold text\n");
    let new = format!("---\nname: migrations\n---\n{MARKER}\nnew text\n");
    atomic_write(&skill, &old)?;
    atomic_write(&foreign, "my own skill")?;
    let desired = BTreeMap::from([
        (skill.display().to_string(), new.clone()),
        (foreign.display().to_string(), new.clone()),
    ]);

    let conflicts = reconcile(&desired, &mut Manifest::new(), &state, false).conflicts;
    assert_eq!(conflicts.len(), 1);
    assert_eq!(fs::read_to_string(&skill)?, old);
    assert!(!state.exists());

    let mut manifest = Manifest::new();
    let reconciled = reconcile(&desired, &mut manifest, &state, true);
    assert_eq!(
        reconciled.conflicts.keys().collect::<Vec<_>>(),
        vec![&foreign.display().to_string()]
    );
    assert_eq!(fs::read_to_string(&skill)?, new);
    assert_eq!(fs::read_to_string(&foreign)?, "my own skill");
    let kept = state.join("retired").join(format!(
        "{}-{}.md",
        sha256_hex(skill.display().to_string().as_bytes()),
        &sha256_hex(old.as_bytes())[..12]
    ));
    assert_eq!(fs::read_to_string(&kept)?, old);
    let replaced = Replaced {
        old_text: kept.display().to_string(),
        was: Was::NotRecorded,
        now: Now::WrittenAgain,
    };
    assert_eq!(
        reconciled.replaced,
        BTreeMap::from([(skill.display().to_string(), replaced)])
    );
    Ok(())
}

#[test]
fn an_owned_file_is_rewritten_when_the_body_changes() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a/SKILL.md");
    let mut manifest = Manifest::new();
    let state = dir.path().join("state");
    for text in ["one", "two"] {
        let body = generated(text);
        assert_eq!(
            write_owned(&path, &body, &mut manifest, &state, true),
            Ok(None)
        );
        assert_eq!(fs::read_to_string(&path)?, body);
        assert_eq!(
            manifest[&path.display().to_string()],
            sha256_hex(body.as_bytes())
        );
    }
    assert_eq!(count_archived(&state), 0);
    Ok(())
}

#[test]
fn exclude_lines_are_added_once_and_existing_lines_stay() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let target = dir.path().join("info/exclude");
    atomic_write(&target, "*.log")?;
    let lines = vec![
        ".claude/skills/lint/".to_owned(),
        ".claude/skills/lint/".to_owned(),
        ".claude/rules/mike-lessons.md".to_owned(),
    ];
    add_exclude_lines(dir.path(), &lines)?;
    add_exclude_lines(dir.path(), &lines)?;
    let text = fs::read_to_string(&target)?;
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        vec![
            "*.log",
            ".claude/skills/lint/",
            ".claude/rules/mike-lessons.md"
        ]
    );
    assert!(text.ends_with('\n'));
    Ok(())
}

#[test]
fn the_git_folder_of_a_plain_checkout_and_of_a_linked_worktree() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let plain = dir.path().join("plain");
    fs::create_dir_all(plain.join(".git"))?;
    assert_eq!(common_dir(&plain), Some(plain.join(".git")));

    let main = dir.path().join("main");
    let linked = dir.path().join("linked");
    fs::create_dir_all(main.join(".git/worktrees/linked"))?;
    fs::create_dir_all(&linked)?;
    fs::write(
        linked.join(".git"),
        format!("gitdir: {}\n", main.join(".git/worktrees/linked").display()),
    )?;
    fs::write(main.join(".git/worktrees/linked/commondir"), "../..\n")?;
    assert_eq!(common_dir(&linked), Some(main.join(".git").canonicalize()?));
    assert_eq!(common_dir(&dir.path().join("missing")), None);
    Ok(())
}

pub(super) fn copies_of(body: &str, paths: &[&PathBuf]) -> BTreeMap<PathBuf, StandingCopy> {
    paths
        .iter()
        .map(|path| {
            let copy = StandingCopy {
                checkout: PathBuf::from("/work/proj"),
                body: body.to_owned(),
            };
            ((*path).clone(), copy)
        })
        .collect()
}

#[test]
fn a_worktree_copy_is_adopted_by_its_marker_and_leaves_with_the_checkouts_file()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    let checkout = dir.path().join("main/rules/mike-lessons.md");
    let stale = dir.path().join("stale/rules/mike-lessons.md");
    let foreign = dir.path().join("foreign/rules/mike-lessons.md");
    let edited = dir.path().join("edited/rules/mike-lessons.md");
    let body = format!("{MARKER}\nnew lessons\n");
    let by_hand = format!("{MARKER}\nnew lessons and my note\n");
    atomic_write(&stale, format!("{MARKER}\nold lessons\n"))?;
    atomic_write(&foreign, "my own rules")?;
    let desired = BTreeMap::from([(checkout.display().to_string(), body.clone())]);
    let copies = copies_of(&body, &[&stale, &foreign, &edited]);
    let mut manifest = Manifest::new();

    let reconciled = reconcile_with_copies(&desired, &copies, &mut manifest, &state, true);
    for path in [&checkout, &stale, &edited] {
        assert_eq!(fs::read_to_string(path)?, body);
    }
    assert_eq!(fs::read_to_string(&foreign)?, "my own rules");
    assert_eq!(
        reconciled.conflicts.keys().collect::<Vec<_>>(),
        vec![&foreign.display().to_string()]
    );
    assert_eq!(
        reconciled.replaced.keys().collect::<Vec<_>>(),
        vec![&stale.display().to_string()]
    );

    fs::write(&edited, &by_hand)?;
    let reconciled = reconcile_with_copies(&desired, &copies, &mut manifest, &state, true);
    assert_eq!(
        reconciled.replaced.keys().collect::<Vec<_>>(),
        vec![&edited.display().to_string()]
    );
    assert_eq!(fs::read_to_string(&edited)?, body);

    let (none, no_copies) = (BTreeMap::new(), BTreeMap::new());
    reconcile_with_copies(&none, &no_copies, &mut manifest, &state, true);
    assert!(!checkout.exists());
    assert!(!stale.exists());
    assert!(!edited.exists());
    assert_eq!(fs::read_to_string(&foreign)?, "my own rules");
    assert_eq!(count_archived(&state), 5);
    Ok(())
}

#[test]
fn a_worktree_that_cannot_be_written_is_reported_and_the_others_are_still_written()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    fs::create_dir_all(dir.path().join("blocked"))?;
    fs::write(dir.path().join("blocked/rules"), "a file, not a folder")?;
    let blocked = dir.path().join("blocked/rules/mike-lessons.md");
    let writable = dir.path().join("writable/rules/mike-lessons.md");
    let copies = copies_of("body", &[&blocked, &writable]);
    let mut manifest = Manifest::new();
    let conflicts =
        reconcile_with_copies(&BTreeMap::new(), &copies, &mut manifest, &state, true).conflicts;
    assert_eq!(
        conflicts.keys().collect::<Vec<_>>(),
        vec![&blocked.display().to_string()]
    );
    assert_eq!(fs::read_to_string(&writable)?, "body");
    assert_eq!(
        manifest.keys().collect::<Vec<_>>(),
        vec![&writable.display().to_string()]
    );
    Ok(())
}

#[test]
fn a_rules_or_skills_folder_linked_outside_the_checkout_is_left_alone_without_an_alarm()
-> anyhow::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("home/.local/state/promotion");
    let (checkout, other) = (dir.path().join("checkout"), dir.path().join("other"));
    let worktree = dir.path().join("worktree");
    for folder in [&checkout, &worktree] {
        fs::create_dir_all(folder.join(".claude"))?;
        symlink(&other, folder.join(".claude/rules"))?;
    }
    fs::create_dir_all(other.join("old"))?;
    fs::write(other.join("old/SKILL.md"), "generated")?;
    symlink(&other, checkout.join(".claude/skills"))?;
    fs::create_dir_all(checkout.join("shared"))?;
    symlink("shared", checkout.join(".codex"))?;

    let standing = checkout.join(".claude/rules/mike-lessons.md");
    let skill = checkout.join(".claude/skills/new/SKILL.md");
    let own = checkout.join(".codex/skills/new/SKILL.md");
    let retired = checkout.join(".claude/skills/old/SKILL.md");
    let copy = worktree.join(".claude/rules/mike-lessons.md");
    let desired: BTreeMap<String, String> = [&standing, &skill, &own]
        .map(|path| (path.display().to_string(), "body".to_owned()))
        .into();
    let mut manifest = Manifest::from([(retired.display().to_string(), sha256_hex(b"generated"))]);

    let copies = copies_of("body", &[&copy]);
    let reconciled = reconcile_with_copies(&desired, &copies, &mut manifest, &state, true);

    assert_eq!(reconciled, Reconciled::default());
    assert!(leads_outside(&checkout, &standing, &state));
    assert!(leads_outside(&checkout, &skill, &state));
    assert!(!leads_outside(&checkout, &own, &state));
    assert!(manifest.contains_key(&retired.display().to_string()));
    assert_eq!(fs::read_dir(&other)?.count(), 1);
    assert_eq!(fs::read_to_string(other.join("old/SKILL.md"))?, "generated");
    assert_eq!(
        fs::read_to_string(checkout.join("shared/skills/new/SKILL.md"))?,
        "body"
    );
    Ok(())
}

#[test]
fn the_operators_own_skills_folder_may_be_a_link() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("home");
    let dotfiles = dir.path().join("dotfiles");
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&dotfiles)?;
    std::os::unix::fs::symlink(&dotfiles, home.join(".claude"))?;
    let skill = home.join(".claude/skills/shared-workflows/SKILL.md");
    let desired = BTreeMap::from([(skill.display().to_string(), "body".to_owned())]);
    let state = home.join(".local/state/promotion");
    assert_eq!(
        reconcile(&desired, &mut Manifest::new(), &state, true),
        Reconciled::default()
    );
    assert_eq!(
        fs::read_to_string(dotfiles.join("skills/shared-workflows/SKILL.md"))?,
        "body"
    );
    Ok(())
}

#[test]
fn a_generated_file_that_became_a_link_is_replaced_and_a_pipe_is_a_conflict() -> anyhow::Result<()>
{
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("home/.local/state/promotion");
    let checkout = dir.path().join("checkout");
    let linked = checkout.join(".claude/rules/mike-lessons.md");
    let pipes = [
        checkout.join(".claude/skills/now/SKILL.md"),
        checkout.join(".claude/skills/old/SKILL.md"),
    ];
    let kept = checkout.join("kept.md");
    let old = generated("lessons");
    atomic_write(&kept, &old)?;
    fs::create_dir_all(checkout.join(".claude/rules"))?;
    std::os::unix::fs::symlink(&kept, &linked)?;
    for pipe in &pipes {
        fs::create_dir_all(pipe.parent().unwrap_or(&checkout))?;
        crate::test_support::make_pipe(pipe)?;
    }
    let desired: BTreeMap<String, String> = [&linked, &pipes[0]]
        .map(|path| (path.display().to_string(), "body".to_owned()))
        .into();
    let mut manifest: Manifest = [&linked, &pipes[1]]
        .map(|path| (path.display().to_string(), sha256_hex(old.as_bytes())))
        .into();

    let conflicts = reconcile(&desired, &mut manifest, &state, true).conflicts;

    let expected = pipes.map(|path| path.display().to_string());
    assert_eq!(conflicts.into_keys().collect::<Vec<_>>(), expected);
    assert_eq!(fs::read_to_string(&linked)?, "body");
    assert_eq!(fs::read_to_string(&kept)?, old);
    Ok(())
}

#[test]
fn an_exclude_file_that_cannot_be_read_as_text_keeps_what_it_holds() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let exclude = dir.path().join("info/exclude");
    fs::create_dir(dir.path().join("info"))?;
    fs::write(&exclude, b"caf\xe9/\n")?;
    assert!(add_exclude_lines(dir.path(), &["mike/".to_owned()]).is_err());
    assert_eq!(fs::read(&exclude)?, b"caf\xe9/\n");
    Ok(())
}

#[test]
fn an_exclude_file_reached_through_a_link_is_not_changed() -> anyhow::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let other = dir.path().join("other");
    fs::create_dir(&other)?;
    fs::write(other.join("exclude"), "theirs\n")?;
    let (folder, file) = (dir.path().join("folder"), dir.path().join("file"));
    fs::create_dir(&folder)?;
    symlink(&other, folder.join("info"))?;
    fs::create_dir_all(file.join("info"))?;
    symlink(other.join("exclude"), file.join("info/exclude"))?;
    for common in [&folder, &file] {
        assert!(add_exclude_lines(common, &["mike/".to_owned()]).is_err());
        assert_eq!(fs::read_to_string(other.join("exclude"))?, "theirs\n");
    }
    Ok(())
}

#[test]
fn a_generated_file_or_folder_that_leads_away_or_nowhere_does_not_stop_the_others()
-> anyhow::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("home/.local/state/promotion");
    let theirs = dir.path().join("theirs.md");
    fs::write(&theirs, "theirs")?;
    let paths = ["file", "nowhere", "blocked", "plain"]
        .map(|name| dir.path().join(name).join(".claude/rules/mike-lessons.md"));
    let [file, nowhere, blocked, plain] = &paths;
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    symlink(&theirs, file)?;
    fs::create_dir_all(dir.path().join("nowhere/.claude"))?;
    symlink("missing", dir.path().join("nowhere/.claude/rules"))?;
    fs::create_dir_all(dir.path().join("blocked/.claude"))?;
    fs::write(dir.path().join("blocked/.claude/rules"), "a file")?;
    fs::create_dir(dir.path().join("plain"))?;
    let desired = paths
        .each_ref()
        .map(|path| (path.display().to_string(), "body".to_owned()))
        .into();

    let conflicts = reconcile(&desired, &mut Manifest::new(), &state, true).conflicts;

    assert_eq!(
        conflicts.into_keys().collect::<Vec<_>>(),
        [blocked.display().to_string()]
    );
    assert_eq!(fs::read_to_string(&theirs)?, "theirs");
    assert_eq!(fs::read_to_string(plain)?, "body");
    assert!(leads_outside(&dir.path().join("file"), file, &state));
    assert!(leads_outside(&dir.path().join("nowhere"), nowhere, &state));
    Ok(())
}

#[test]
fn a_generated_file_that_cannot_be_removed_is_reported_and_the_others_are_still_written()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    fs::create_dir(&state)?;
    fs::write(state.join("retired"), "a file where the archive belongs")?;
    let (old, new) = (dir.path().join("old.md"), dir.path().join("new.md"));
    let body = generated("lessons");
    fs::write(&old, &body)?;
    let name = |path: &Path| path.display().to_string();
    let mut manifest = Manifest::from([(name(&old), sha256_hex(body.as_bytes()))]);
    let desired = BTreeMap::from([(name(&new), "body".to_owned())]);
    let conflicts = reconcile(&desired, &mut manifest, &state, true).conflicts;
    assert_eq!(conflicts.into_keys().collect::<Vec<_>>(), [name(&old)]);
    assert_eq!(
        manifest.into_keys().collect::<Vec<_>>(),
        [name(&new), name(&old)]
    );
    assert_eq!(fs::read_to_string(&old)?, body);
    Ok(())
}
