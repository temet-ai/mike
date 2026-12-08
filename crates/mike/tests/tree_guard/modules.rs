use std::collections::{HashMap, HashSet};

use crate::scan::{ChildMod, FileScan};

#[derive(Debug, Default)]
pub(crate) struct TestOnly {
    files: HashSet<String>,
    dirs: Vec<String>,
}

impl TestOnly {
    pub(crate) fn from_scans(scans: &[FileScan]) -> Self {
        let by_path: HashMap<&str, &FileScan> =
            scans.iter().map(|s| (s.path.as_str(), s)).collect();
        let mut pending: Vec<&ChildMod> = scans
            .iter()
            .flat_map(|s| s.children.iter())
            .filter(|c| c.test)
            .collect();
        let mut out = Self::default();
        while let Some(child) = pending.pop() {
            if let Some(dir) = &child.dir {
                out.dirs.push(format!("{dir}/"));
            }
            for file in &child.files {
                if out.files.insert(file.clone())
                    && let Some(scan) = by_path.get(file.as_str())
                {
                    pending.extend(scan.children.iter());
                }
            }
        }
        out
    }

    pub(crate) fn contains(&self, scan: &FileScan) -> bool {
        scan.whole_file_test
            || self.files.contains(&scan.path)
            || self.dirs.iter().any(|dir| scan.path.starts_with(dir))
    }
}
