use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};

#[path = "test_executable.rs"]
mod test_executable;

const BUILT_INTO_CRATE_MIKE: &str = "migrations";

pub fn main() {
    let sources = match sources(Path::new("src")) {
        Ok(sources) => sources,
        Err(error) => panic!("cannot list the files under src: {error}"),
    };
    println!("cargo::rerun-if-changed=../query_files.rs");
    for file in &sources {
        println!("cargo::rerun-if-changed={}", file.display());
    }
    println!("cargo::rustc-check-cfg=cfg(query_files, values(any()))");
    match digest(&sources) {
        Ok(digest) => println!("cargo::rustc-cfg=query_files=\"{digest:016x}\""),
        Err(error) => panic!("cannot read the query files under src: {error}"),
    }
    if !Path::new("src/main.rs").exists() {
        test_executable::main();
    }
}

pub fn sources(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut unread = vec![root.to_owned()];
    while let Some(folder) = unread.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type()?.is_dir() {
                found.extend((has_extension(&path, "rs") || is_query(&path)).then_some(path));
            } else if entry.file_name() != BUILT_INTO_CRATE_MIKE {
                unread.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

pub fn digest(sources: &[PathBuf]) -> io::Result<u64> {
    let mut hasher = DefaultHasher::new();
    for file in sources.iter().filter(|file| is_query(file)) {
        file.hash(&mut hasher);
        std::fs::read(file)?.hash(&mut hasher);
    }
    Ok(hasher.finish())
}

fn is_query(path: &Path) -> bool {
    has_extension(path, "sql")
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|found| found == extension)
}
