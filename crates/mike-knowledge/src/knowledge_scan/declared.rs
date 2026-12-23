use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use super::machine::INSTRUCTIONS_SOURCE;
use crate::store::persistence::project_knowledge::{MEMORY_SOURCE, SKILLS_SOURCE};
use crate::workspace::inside::{self, PathError, TEXT_LIMIT};

const CONFIG_PATH: &str = ".mike/knowledge.json";

#[derive(Debug, PartialEq, Eq)]
pub struct DeclaredSource {
    pub name: String,
    pub root: PathBuf,
    pub excludes: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DeclaredError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the knowledge declaration cannot be used: {0}")]
    Refused(PathError),
    #[error("{path} is not a valid knowledge declaration: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path} declares source {name:?} with {reason}")]
    Invalid {
        path: PathBuf,
        name: String,
        reason: &'static str,
    },
}

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    sources: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    path: String,
    #[serde(default)]
    exclude: Vec<String>,
}

fn stays_inside(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn reject(entry: &Entry) -> Option<&'static str> {
    if entry.name.trim().is_empty() {
        return Some("an empty name");
    }
    if entry.name == MEMORY_SOURCE
        || entry.name == SKILLS_SOURCE
        || entry.name == INSTRUCTIONS_SOURCE
    {
        return Some("a name reserved for the proxy's own scan");
    }
    if !stays_inside(&entry.path) {
        return Some("a path that is not relative to the repository");
    }
    if !entry.exclude.iter().all(|exclude| stays_inside(exclude)) {
        return Some("an exclude that is not relative to the source");
    }
    None
}

pub fn parse(
    location_root: &Path,
    config_path: &Path,
    text: &str,
) -> Result<Vec<DeclaredSource>, DeclaredError> {
    let config: Config = serde_json::from_str(text).map_err(|source| DeclaredError::Parse {
        path: config_path.to_path_buf(),
        source,
    })?;
    let mut names = std::collections::HashSet::new();
    for entry in &config.sources {
        if !names.insert(&entry.name) {
            return Err(DeclaredError::Invalid {
                path: config_path.to_owned(),
                name: entry.name.clone(),
                reason: "a duplicate name",
            });
        }
    }
    config
        .sources
        .into_iter()
        .map(|entry| match reject(&entry) {
            Some(reason) => Err(DeclaredError::Invalid {
                path: config_path.to_path_buf(),
                name: entry.name,
                reason,
            }),
            None => Ok(DeclaredSource {
                root: location_root.join(&entry.path),
                name: entry.name,
                excludes: entry.exclude,
            }),
        })
        .collect()
}

pub async fn read(location_root: &str) -> Result<Vec<DeclaredSource>, DeclaredError> {
    let root = Path::new(location_root);
    let config_path = root.join(CONFIG_PATH);
    let bytes = match inside::load(root, Path::new(CONFIG_PATH), TEXT_LIMIT).await {
        Ok(bytes) => bytes,
        Err(error) if error.is_missing() => return Ok(Vec::new()),
        Err(error @ PathError::Outside { .. }) => {
            tracing::warn!(root = location_root, %error, "knowledge scan: the declaration was left out");
            return Ok(Vec::new());
        }
        Err(PathError::Io { source, .. }) => {
            return Err(DeclaredError::Io {
                path: config_path,
                source,
            });
        }
        Err(error) => return Err(DeclaredError::Refused(error)),
    };
    let mut sources = parse(root, &config_path, &String::from_utf8_lossy(&bytes))?;
    sources.retain(|source| stays_in_checkout(root, source));
    Ok(sources)
}

fn stays_in_checkout(root: &Path, source: &DeclaredSource) -> bool {
    match inside::resolve(root, &source.root) {
        Err(error @ PathError::Outside { .. }) => {
            tracing::warn!(source = source.name, %error, "knowledge scan: a declared source was left out");
            false
        }
        Ok(_) | Err(_) => true,
    }
}
