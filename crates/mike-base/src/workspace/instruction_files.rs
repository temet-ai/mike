use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::home_folder::boundary;
use super::inside::{self, PathError};

const ROOT_FILES: [(&str, InstructionKind); 4] = [
    ("AGENTS.md", InstructionKind::AgentsMd),
    ("CLAUDE.local.md", InstructionKind::ClaudeMd),
    ("CLAUDE.md", InstructionKind::ClaudeMd),
    (".claude/CLAUDE.md", InstructionKind::ClaudeMd),
];
const MAX_DEPTH: usize = 8;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionKind {
    ClaudeMd,
    AgentsMd,
    Rule,
    Agent,
    Skill,
}

impl InstructionKind {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::ClaudeMd => "claude_md",
            Self::AgentsMd => "agents_md",
            Self::Rule => "rule",
            Self::Agent => "agent",
            Self::Skill => "skill",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "claude_md" => Some(Self::ClaudeMd),
            "agents_md" => Some(Self::AgentsMd),
            "rule" => Some(Self::Rule),
            "agent" => Some(Self::Agent),
            "skill" => Some(Self::Skill),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionFile {
    pub rel_path: String,
    pub kind: InstructionKind,
    pub sha256: String,
    pub bytes: i64,
}

pub fn instruction_files(root: &Path) -> Vec<InstructionFile> {
    let Ok(base) = std::fs::canonicalize(root) else {
        return Vec::new();
    };
    let found = candidates(&base);
    let mut files: Vec<InstructionFile> = found
        .into_iter()
        .filter_map(|(rel, kind)| read_file(&base, &rel, kind))
        .collect();
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    files
}

fn read_file(base: &Path, rel: &Path, kind: InstructionKind) -> Option<InstructionFile> {
    let bytes = inside::read_within(boundary(base), &base.join(rel), MAX_FILE_BYTES).ok()?;
    Some(InstructionFile {
        rel_path: rel.to_string_lossy().into_owned(),
        kind,
        sha256: hex::encode(Sha256::digest(&bytes)),
        bytes: i64::try_from(bytes.len()).unwrap_or(i64::MAX),
    })
}

fn markdown_under(
    base: &Path,
    rel: &str,
    kind: InstructionKind,
) -> Vec<(PathBuf, InstructionKind)> {
    let mut found = Vec::new();
    walk(base, Path::new(rel), 0, &mut found);
    found.into_iter().map(|rel| (rel, kind)).collect()
}

fn walk(base: &Path, rel: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let dir = base.join(rel);
    if depth > MAX_DEPTH || !inside::stays_within(boundary(base), &dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let child = rel.join(entry.file_name());
        let path = base.join(&child);
        if path.is_dir() {
            walk(base, &child, depth + 1, found);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(child);
        }
    }
}

fn skill_files(base: &Path) -> Vec<(PathBuf, InstructionKind)> {
    let skills = Path::new(".claude/skills");
    let dir = base.join(skills);
    if !inside::stays_within(boundary(base), &dir) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().metadata().map_or(true, |meta| meta.is_dir()))
        .map(|entry| skills.join(entry.file_name()).join("SKILL.md"))
        .map(|rel| (rel, InstructionKind::Skill))
        .collect()
}

#[cfg(test)]
#[path = "instruction_files_tests.rs"]
mod tests;

fn candidates(base: &Path) -> Vec<(PathBuf, InstructionKind)> {
    let mut found: Vec<(PathBuf, InstructionKind)> = ROOT_FILES
        .iter()
        .map(|(rel, kind)| (PathBuf::from(rel), *kind))
        .collect();
    found.extend(markdown_under(base, ".claude/rules", InstructionKind::Rule));
    found.extend(markdown_under(
        base,
        ".claude/agents",
        InstructionKind::Agent,
    ));
    found.extend(skill_files(base));
    found
}
pub type Cache = std::collections::BTreeMap<String, (String, String)>;

pub fn cached_files(
    root: &Path,
    cache: &mut Cache,
    dirty: &[String],
    bytes: &mut i64,
) -> Result<Vec<InstructionFile>, crate::store::persistence::PersistError> {
    use crate::store::persistence::PersistError;
    let fail = |e: std::io::Error| PersistError::DataInvariant(e.to_string());
    let base = std::fs::canonicalize(root).map_err(fail)?;
    let mut next = Cache::new();
    let mut files = Vec::new();
    for (rel, kind) in candidates(&base) {
        let path = base.join(&rel);
        let file = match inside::open_within(boundary(&base), &path) {
            Ok(file) => file,
            Err(e) if e.is_missing() => continue,
            Err(PathError::Io { source, .. }) => return Err(fail(source)),
            Err(_) => continue,
        };
        let meta = file.metadata().map_err(fail)?;
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let stamp = crate::location_work::stamp(&meta);
        let rel_path = rel.to_string_lossy().into_owned();
        let forced = dirty
            .iter()
            .any(|p| p == "*" || Path::new(p) == root.join(&rel));
        let sha256 = match cache.get(&rel_path) {
            Some((prior, hash)) if !forced && prior == &stamp => hash.clone(),
            _ => {
                let body = inside::read_open(&file, &path, MAX_FILE_BYTES)
                    .map_err(|e| PersistError::DataInvariant(e.to_string()))?;
                if crate::location_work::stamp(&std::fs::metadata(&path).map_err(fail)?) != stamp {
                    return Err(PersistError::DataInvariant(
                        "instruction changed during read".into(),
                    ));
                }
                *bytes += body.len() as i64;
                hex::encode(Sha256::digest(&body))
            }
        };
        next.insert(rel_path.clone(), (stamp, sha256.clone()));
        files.push(InstructionFile {
            rel_path,
            kind,
            sha256,
            bytes: meta.len() as i64,
        });
    }
    *cache = next;
    Ok(files)
}
