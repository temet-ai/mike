use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

const SKIPPED_DIRS: [&str; 5] = [
    "target",
    "migrations",
    "tests",
    "test_support",
    "node_modules",
];

#[derive(Debug)]
pub(crate) struct SourceFile {
    pub(crate) path: String,
    pub(crate) text: String,
}

#[derive(Debug, Default)]
pub(crate) struct Tree {
    pub(crate) rust: Vec<SourceFile>,
    pub(crate) sql: Vec<SourceFile>,
}

pub(crate) fn load(root: &Path) -> Result<Tree> {
    let mut tree = Tree::default();
    visit(root, "crates", &mut tree)?;
    tree.rust.sort_by(|a, b| a.path.cmp(&b.path));
    tree.sql.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(tree)
}

fn visit(root: &Path, rel: &str, tree: &mut Tree) -> Result<()> {
    let dir = root.join(rel);
    let entries = fs::read_dir(&dir).with_context(|| format!("list {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("list {}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let child = format!("{rel}/{name}");
        let kind = entry.file_type().with_context(|| format!("stat {child}"))?;
        if kind.is_dir() {
            if !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                visit(root, &child, tree)?;
            }
        } else if kind.is_file() {
            take(root, child, &name, tree)?;
        }
    }
    Ok(())
}

fn take(root: &Path, child: String, name: &str, tree: &mut Tree) -> Result<()> {
    let bucket = if name.ends_with(".rs") && !name.ends_with("_tests.rs") {
        &mut tree.rust
    } else if name.ends_with(".sql") {
        &mut tree.sql
    } else {
        return Ok(());
    };
    let text = fs::read_to_string(root.join(&child)).with_context(|| format!("read {child}"))?;
    bucket.push(SourceFile { path: child, text });
    Ok(())
}

pub(crate) fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

pub(crate) fn file_stem(path: &str) -> &str {
    let name = file_name(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

pub(crate) fn clean_join(base: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}
