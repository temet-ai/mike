use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::cfg::{TestModule, mask};
use super::lexer::code_lines;

pub struct SourceFile {
    pub rel: String,
    pub code: Vec<String>,
    pub test: Vec<bool>,
}

impl SourceFile {
    pub fn shipped(&self, line: usize) -> bool {
        !self.test[line]
    }
}

struct Loaded {
    path: PathBuf,
    file: SourceFile,
    modules: Vec<TestModule>,
}

pub fn load(root: &Path) -> Vec<SourceFile> {
    let root = &normalize(root);
    let mut paths = Vec::new();
    let crates = root.join("crates");
    let mut members: Vec<PathBuf> = std::fs::read_dir(&crates)
        .unwrap_or_else(|error| panic!("read {}: {error}", crates.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path().join("src")))
        .filter(|src| src.is_dir())
        .collect();
    members.sort();
    for src in &members {
        rust_files(src, &mut paths);
    }
    let loaded: Vec<Loaded> = paths.into_iter().map(|path| read(root, path)).collect();
    let mut excluded_files = HashSet::new();
    let mut excluded_dirs = HashSet::new();
    for item in &loaded {
        for module in &item.modules {
            exclude(&item.path, module, &mut excluded_files, &mut excluded_dirs);
        }
    }
    loaded
        .into_iter()
        .filter(|item| {
            !excluded_files.contains(&item.path)
                && !item.path.ancestors().any(|dir| excluded_dirs.contains(dir))
        })
        .map(|item| item.file)
        .collect()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "tests") {
                rust_files(&path, out);
            }
        } else if is_shipped_name(&path) {
            out.push(path);
        }
    }
}

fn is_shipped_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    name.ends_with(".rs") && !name.ends_with("tests.rs")
}

fn read(root: &Path, path: PathBuf) -> Loaded {
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let raw: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let code = code_lines(&text);
    let masked = mask(&raw, &code);
    let rel = path
        .strip_prefix(root)
        .unwrap_or(&path)
        .to_string_lossy()
        .into_owned();
    Loaded {
        path,
        file: SourceFile {
            rel,
            code,
            test: masked.test,
        },
        modules: masked.modules,
    }
}

fn exclude(
    parent: &Path,
    module: &TestModule,
    files: &mut HashSet<PathBuf>,
    dirs: &mut HashSet<PathBuf>,
) {
    let dir = parent.parent().unwrap_or(Path::new("."));
    if let Some(path) = &module.path {
        let file = normalize(&dir.join(path));
        let module_dir = if file.file_name().is_some_and(|name| name == "mod.rs") {
            file.parent().map(Path::to_path_buf)
        } else {
            Some(file.with_extension(""))
        };
        files.insert(file);
        dirs.extend(module_dir);
        return;
    }
    let stem = parent
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let base = if matches!(stem, "mod" | "lib" | "main") {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };
    files.insert(base.join(format!("{}.rs", module.name)));
    dirs.insert(base.join(&module.name));
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}
