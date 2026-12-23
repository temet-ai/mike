use std::fs;
use std::path::{Path, PathBuf};

const PATHS_AT_COMPILE_TIME: [&str; 3] = [
    "env!(\"CARGO_MANIFEST_DIR\")",
    "env!(\"CARGO_BIN_EXE_",
    concat!("insta", "::"),
];

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn no_crate_contains_the_path_of_the_checkout_it_was_built_in() -> anyhow::Result<()> {
    let crates = Path::new("..").canonicalize()?;
    let mut files = Vec::new();
    for entry in fs::read_dir(&crates)? {
        let folder = entry?.path();
        for part in ["src", "tests"].map(|part| folder.join(part)) {
            if part.is_dir() {
                rust_files(&part, &mut files)?;
            }
        }
    }
    assert!(files.len() > 1_000, "read only {} files", files.len());
    let mut with_a_path = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file)?;
        if PATHS_AT_COMPILE_TIME.iter().any(|path| text.contains(path)) {
            with_a_path.push(file.strip_prefix(&crates)?.display().to_string());
        }
    }
    assert!(
        with_a_path.is_empty(),
        "{with_a_path:?} contain the path of their checkout, so every new checkout compiles them \
         and the crates above them again. In a test use test_paths::crate_dir() or \
         mike_program(), and compare with a file instead of insta, whose macros hold the path"
    );
    Ok(())
}
