use std::fs;
use std::path::Path;

use super::{InstructionKind, instruction_files};

fn write(path: &Path, contents: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)?;
    Ok(())
}

fn listed(root: &Path) -> Vec<(String, InstructionKind)> {
    instruction_files(root)
        .into_iter()
        .map(|file| (file.rel_path, file.kind))
        .collect()
}

#[test]
fn instruction_files_in_a_checkout_lists_each_kind_sorted_by_path() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    write(&root.join("CLAUDE.md"), "claude")?;
    write(&root.join("AGENTS.md"), "agents")?;
    write(&root.join("CLAUDE.local.md"), "local")?;
    write(&root.join(".claude/CLAUDE.md"), "inner")?;
    write(&root.join(".claude/rules/a.md"), "rule a")?;
    write(&root.join(".claude/rules/deep/b.md"), "rule b")?;
    write(&root.join(".claude/rules/notes.txt"), "not markdown")?;
    write(&root.join(".claude/agents/x.md"), "agent")?;
    write(&root.join(".claude/skills/.mike-installed.json"), "{}")?;
    write(&root.join(".claude/skills/s/SKILL.md"), "skill")?;
    write(&root.join(".claude/skills/s/reference.md"), "not the skill")?;
    write(&root.join("src/CLAUDE.md"), "nested, loaded on demand")?;

    let mut cache = super::Cache::new();
    let mut bytes = 0;
    let cached = super::cached_files(root, &mut cache, &[], &mut bytes)?;
    assert!(cached.iter().any(|file| {
        file.kind == InstructionKind::Skill && file.rel_path == ".claude/skills/s/SKILL.md"
    }));
    assert_eq!(
        listed(root),
        vec![
            (".claude/CLAUDE.md".to_owned(), InstructionKind::ClaudeMd),
            (".claude/agents/x.md".to_owned(), InstructionKind::Agent),
            (".claude/rules/a.md".to_owned(), InstructionKind::Rule),
            (".claude/rules/deep/b.md".to_owned(), InstructionKind::Rule),
            (
                ".claude/skills/s/SKILL.md".to_owned(),
                InstructionKind::Skill
            ),
            ("AGENTS.md".to_owned(), InstructionKind::AgentsMd),
            ("CLAUDE.local.md".to_owned(), InstructionKind::ClaudeMd),
            ("CLAUDE.md".to_owned(), InstructionKind::ClaudeMd),
        ]
    );
    Ok(())
}

#[test]
fn instruction_files_hash_and_size_follow_the_contents() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    write(&tmp.path().join("CLAUDE.md"), "abc")?;

    let files = instruction_files(tmp.path());

    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(files[0].bytes, 3);
    Ok(())
}

#[test]
fn instruction_files_in_a_folder_without_any_is_empty() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    assert!(instruction_files(tmp.path()).is_empty());
    assert!(instruction_files(&tmp.path().join("missing")).is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn instruction_files_skip_a_symlinked_folder_outside_the_root() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("repo");
    let outside = tmp.path().join("shared-rules");
    write(&outside.join("far.md"), "outside")?;
    write(&root.join(".claude/rules/near.md"), "inside")?;
    std::os::unix::fs::symlink(&outside, root.join(".claude/rules/linked"))?;
    write(&root.join("docs/inner.md"), "inside")?;
    std::os::unix::fs::symlink(root.join("docs"), root.join(".claude/rules/docs"))?;

    let paths: Vec<String> = listed(&root).into_iter().map(|(path, _)| path).collect();

    assert_eq!(
        paths,
        vec![
            ".claude/rules/docs/inner.md".to_owned(),
            ".claude/rules/near.md".to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn instruction_files_skip_a_file_linked_from_outside_the_root() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("repo");
    write(&tmp.path().join("far.md"), "outside")?;
    write(&root.join("AGENTS.md"), "inside")?;
    std::fs::create_dir_all(root.join(".claude/rules"))?;
    std::os::unix::fs::symlink("AGENTS.md", root.join("CLAUDE.md"))?;
    for link in ["CLAUDE.local.md", ".claude/rules/far.md"] {
        std::os::unix::fs::symlink(tmp.path().join("far.md"), root.join(link))?;
    }
    let paths: Vec<String> = listed(&root).into_iter().map(|(path, _)| path).collect();
    assert_eq!(paths, vec!["AGENTS.md", "CLAUDE.md"]);
    let cached = super::cached_files(&root, &mut Default::default(), &[], &mut 0)?;
    let mut paths: Vec<String> = cached.into_iter().map(|file| file.rel_path).collect();
    paths.sort();
    assert_eq!(paths, vec!["AGENTS.md", "CLAUDE.md"]);
    Ok(())
}
