use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::files::{self, ScanError, SourceKind};
use super::sync::Spec;
use crate::store::persistence::project_knowledge::DocumentInput;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct File {
    stamp: String,
    hash: String,
    included: bool,
}

pub(crate) type Manifest = BTreeMap<String, File>;

#[derive(Default)]
pub(crate) struct Delta {
    pub files: Manifest,
    pub changed: Vec<DocumentInput>,
    pub bytes: i64,
    pub unchanged: i64,
}

impl Delta {
    pub fn fingerprint(&self) -> String {
        let mut input = String::new();
        for (path, file) in &self.files {
            if file.included {
                input.push_str(path);
                input.push('\0');
                input.push_str(&file.hash);
                input.push('\n');
            }
        }
        files::hex_digest(input.as_bytes())
    }

    pub fn current(&self) -> Vec<&str> {
        self.files
            .iter()
            .filter(|(_, f)| f.included)
            .map(|(path, _)| path.as_str())
            .collect()
    }
}

pub(crate) fn collect(
    spec: &Spec,
    mut previous: Manifest,
    dirty: &[String],
    audit: bool,
) -> Result<Delta, ScanError> {
    let root = &spec.root;
    let before = identity(root)?;
    let paths = files::selected(root, spec.kind, &spec.scope)?;
    let mut result = Delta::default();
    let force = audit || dirty.iter().any(|p| p == "*");
    for path in paths {
        let key = files::relative(root, &path);
        let old = previous.remove(&key);
        let stamp = identity(&path)?;
        let event = force || dirty.iter().any(|p| path == Path::new(p));
        let entry = match old {
            Some(file) if !event && file.stamp == stamp => file,
            old => {
                let doc = files::read_document(root, &path, spec.kind)?;
                if identity(&path)? != stamp {
                    return Err(ScanError::Changed { path });
                }
                result.add(doc, old, stamp, spec.kind)
            }
        };
        if result.files.insert(key, entry).is_some() {
            return Err(ScanError::Changed { path });
        }
    }
    if identity(root)? != before {
        return Err(ScanError::Changed { path: root.clone() });
    }
    Ok(result)
}

impl Delta {
    fn add(
        &mut self,
        doc: DocumentInput,
        old: Option<File>,
        stamp: String,
        kind: SourceKind,
    ) -> File {
        let bytes = doc.body.len() as i64;
        self.bytes += bytes;
        let file = File {
            stamp,
            hash: doc.content_hash.clone(),
            included: kind != SourceKind::Instructions || !files::is_generated(&doc.body),
        };
        if old
            .as_ref()
            .is_some_and(|f| f.hash == file.hash && f.included == file.included)
        {
            self.unchanged += bytes;
        } else if file.included {
            self.changed.push(doc);
        }
        file
    }
}

fn identity(path: &Path) -> Result<String, ScanError> {
    let meta = fs::metadata(path).map_err(|source| ScanError::Io {
        path: path.to_owned(),
        source,
    })?;
    Ok(crate::location_work::stamp(&meta))
}
