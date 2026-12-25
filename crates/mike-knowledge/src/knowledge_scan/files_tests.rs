use super::files::{ScanError, Scope, SourceKind, collect_excluding};
use crate::store::persistence::project_knowledge::DocumentInput;
use serde_json::json;
use std::fs;

fn collect_scoped(root: &std::path::Path, scope: &Scope) -> Result<Vec<DocumentInput>, ScanError> {
    super::files::collect(root, SourceKind::Instructions, scope)
}

fn collect(root: &std::path::Path, kind: SourceKind) -> Result<Vec<DocumentInput>, ScanError> {
    collect_excluding(root, kind, &[])
}

fn write(root: &std::path::Path, relative: &str, text: &str) -> anyhow::Result<()> {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

#[test]
fn collect_memory_reads_every_markdown_file_except_the_index() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(
        dir.path(),
        "feedback-a.md",
        "---\nname: feedback-a\ndescription: A\nmetadata:\n  type: feedback\n---\nBody A",
    )?;
    write(dir.path(), "plain.md", "# Plain heading\n\ntext")?;
    write(dir.path(), "MEMORY.md", "- [a](feedback-a.md)")?;
    write(dir.path(), "notes.txt", "ignored")?;
    let documents = collect(dir.path(), SourceKind::Memory)?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(paths, vec!["feedback-a.md", "plain.md"]);
    assert_eq!(documents[0].title, "feedback-a");
    assert_eq!(documents[0].kind, "feedback");
    assert_eq!(documents[0].status, "unknown");
    assert_eq!(documents[0].metadata["description"], json!("A"));
    assert_eq!(documents[1].title, "Plain heading");
    assert_eq!(documents[1].kind, "memory");
    Ok(())
}

#[test]
fn collect_memory_keeps_the_full_body_and_a_matching_hash() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let body = format!("---\nname: long\n---\n{}", "line of text\n".repeat(2000));
    write(dir.path(), "long.md", &body)?;
    let documents = collect(dir.path(), SourceKind::Memory)?;
    assert_eq!(documents[0].body, body);
    assert_eq!(
        documents[0].content_hash,
        super::files::hex_digest(body.as_bytes())
    );
    Ok(())
}

#[test]
fn collect_skills_reads_only_skill_files_one_level_down() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(
        dir.path(),
        "alpha/SKILL.md",
        "---\nname: alpha\ndescription: Does alpha\n---\nSteps",
    )?;
    write(dir.path(), "alpha/references/extra.md", "extra")?;
    write(dir.path(), "beta/SKILL.md", "no frontmatter here")?;
    write(dir.path(), "gamma/notes.md", "not a skill")?;
    let documents = collect(dir.path(), SourceKind::Skills)?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(paths, vec!["alpha/SKILL.md", "beta/SKILL.md"]);
    assert_eq!(documents[0].kind, "skill");
    assert_eq!(documents[1].title, "beta");
    Ok(())
}

#[test]
fn collect_tree_leaves_out_thread_worklogs_that_live_in_work_threads() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(
        dir.path(),
        "threads/spawn-into-mike/worklog.md",
        "# Thread: spawn",
    )?;
    write(dir.path(), "threads/spawn-into-mike/notes.md", "# Notes")?;
    write(dir.path(), "research/worklog.md", "# A research log")?;
    write(dir.path(), "plan.md", "# Plan")?;
    let documents = collect(dir.path(), SourceKind::Tree)?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "plan.md",
            "research/worklog.md",
            "threads/spawn-into-mike/notes.md"
        ]
    );
    Ok(())
}

fn instructions_scope() -> Scope {
    Scope {
        includes: vec![
            "CLAUDE.md".into(),
            "AGENTS.md".into(),
            ".claude/rules".into(),
            ".claude/agents".into(),
        ],
        ..Scope::default()
    }
}

#[test]
fn collect_instructions_reads_only_the_named_files_and_directories_with_their_relative_paths()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(dir.path(), "CLAUDE.md", "# Project rules")?;
    write(dir.path(), "AGENTS.md", "# Agents")?;
    write(dir.path(), "README.md", "# Readme, not named")?;
    write(dir.path(), "docs/guide.md", "# Guide, not named")?;
    write(dir.path(), ".claude/rules/testing.md", "# Testing")?;
    write(dir.path(), ".claude/rules/nested/deep.md", "# Deep")?;
    write(dir.path(), ".claude/rules/notes.txt", "not markdown")?;
    write(
        dir.path(),
        ".claude/agents/dev.md",
        "---\nname: dev\ndescription: Developer\n---\nBody",
    )?;
    write(dir.path(), ".claude/skills/alpha/SKILL.md", "not named")?;
    write(dir.path(), ".claude/settings.json", "{}")?;
    let documents = collect_scoped(dir.path(), &instructions_scope())?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            ".claude/agents/dev.md",
            ".claude/rules/nested/deep.md",
            ".claude/rules/testing.md",
            "AGENTS.md",
            "CLAUDE.md",
        ]
    );
    assert_eq!(documents[0].title, "dev");
    assert_eq!(documents[0].kind, "instruction");
    assert_eq!(documents[4].title, "Project rules");
    Ok(())
}

#[test]
fn collect_instructions_skips_the_generated_lessons_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(
        dir.path(),
        ".claude/rules/mike-lessons.md",
        "<!-- mike-learning-generated:v1 -->\n\n# Lessons\n- one",
    )?;
    write(dir.path(), ".claude/rules/kept.md", "# Kept")?;
    let documents = collect_scoped(dir.path(), &instructions_scope())?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(paths, vec![".claude/rules/kept.md"]);
    Ok(())
}

#[test]
fn collect_instructions_with_nothing_named_present_is_empty() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(dir.path(), "README.md", "# Readme")?;
    assert!(collect_scoped(dir.path(), &instructions_scope())?.is_empty());
    Ok(())
}

#[test]
fn collect_instructions_adds_an_extra_file_outside_the_root_under_its_file_name()
-> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    write(home.path(), "rules/style.md", "# Style")?;
    write(home.path(), "CLAUDE.md", "# Global")?;
    let scope = Scope {
        extras: vec![
            home.path().join("CLAUDE.md"),
            home.path().join("missing.md"),
        ],
        ..Scope::default()
    };
    let documents = collect_scoped(&home.path().join("rules"), &scope)?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(paths, vec!["CLAUDE.md", "style.md"]);
    Ok(())
}

#[test]
fn collect_records_a_frontmatter_problem_without_dropping_the_document() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(dir.path(), "odd.md", "---\nname: x\nbroken line\n---\nbody")?;
    let documents = collect(dir.path(), SourceKind::Memory)?;
    assert_eq!(documents.len(), 1);
    assert!(documents[0].metadata.get("frontmatter_error").is_some());
    Ok(())
}

#[test]
fn collect_rejects_a_file_that_is_not_utf8() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("bad.md"), [0xff, 0xfe, 0x00])?;
    let result = collect(dir.path(), SourceKind::Memory);
    assert!(matches!(result, Err(ScanError::NotUtf8 { .. })));
    Ok(())
}

#[test]
fn collect_reports_a_missing_root_as_an_io_error() {
    let result = collect(
        std::path::Path::new("/nonexistent/mike-scan-root"),
        SourceKind::Memory,
    );
    assert!(matches!(result, Err(ScanError::Io { .. })));
}

fn found_within(
    checkout: &std::path::Path,
    root: &str,
    kind: SourceKind,
    scope: &Scope,
) -> Result<Vec<String>, ScanError> {
    let root = checkout.join(root);
    let paths = super::files::selected(&root, kind, scope, Some(checkout))?;
    paths
        .iter()
        .map(|path| super::files::read_document(&root, path, kind, Some(checkout)))
        .map(|read| read.map(|document| document.relative_path))
        .collect()
}

#[test]
fn scan_of_a_checkout_leaves_out_links_that_lead_outside_it_and_keeps_its_own() -> anyhow::Result<()>
{
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let (repo, outside) = (dir.path().join("repo"), dir.path().join("outside"));
    write(&outside, "x/SKILL.md", "outside")?;
    write(&outside, "note.md", "outside")?;
    write(&repo, "AGENTS.md", "ours")?;
    write(&repo, ".agents/skills/own/SKILL.md", "ours")?;
    write(&repo, ".claude/rules/kept.md", "ours")?;
    fs::create_dir_all(repo.join(".claude/skills"))?;
    symlink("AGENTS.md", repo.join("CLAUDE.md"))?;
    symlink("../../.agents/skills/own", repo.join(".claude/skills/own"))?;
    symlink(outside.join("x"), repo.join(".claude/skills/x"))?;
    symlink(&outside, repo.join(".claude/agents"))?;
    symlink(&outside, repo.join("docs"))?;

    let named = found_within(&repo, "", SourceKind::Instructions, &instructions_scope())?;
    assert_eq!(
        named,
        vec![".claude/rules/kept.md", "AGENTS.md", "CLAUDE.md"]
    );
    let everything = Scope::default();
    let skills = found_within(&repo, ".claude/skills", SourceKind::Skills, &everything)?;
    assert_eq!(skills, vec!["own/SKILL.md"]);
    assert!(found_within(&repo, "docs", SourceKind::Tree, &everything)?.is_empty());

    symlink(outside.join("note.md"), repo.join("late.md"))?;
    let read =
        super::files::read_document(&repo, &repo.join("late.md"), SourceKind::Tree, Some(&repo));
    assert!(matches!(read, Err(ScanError::Io { .. })));
    Ok(())
}

#[test]
fn scan_of_the_operators_own_folder_follows_its_links() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(dir.path(), "dotfiles/x/SKILL.md", "mine")?;
    fs::create_dir_all(dir.path().join("home/skills"))?;
    std::os::unix::fs::symlink(
        dir.path().join("dotfiles/x"),
        dir.path().join("home/skills/x"),
    )?;
    let documents = collect(&dir.path().join("home/skills"), SourceKind::Skills)?;
    assert_eq!(documents.len(), 1);
    Ok(())
}

#[test]
fn scan_leaves_out_a_document_over_the_size_limit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    write(dir.path(), "kept.md", "kept")?;
    fs::File::create(dir.path().join("large.md"))?.set_len(super::files::MAX_DOCUMENT_BYTES + 1)?;
    let documents = collect(dir.path(), SourceKind::Tree)?;
    let paths: Vec<&str> = documents.iter().map(|d| d.relative_path.as_str()).collect();
    assert_eq!(paths, vec!["kept.md"]);
    Ok(())
}
