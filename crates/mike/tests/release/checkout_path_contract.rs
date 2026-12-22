use std::fs;
use std::path::{Path, PathBuf};

const PATH_AT_COMPILE_TIME: &str = "env!(\"CARGO_MANIFEST_DIR\")";
const THE_PROGRAM: &str = "mike/src/main.rs";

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
        let source = entry?.path().join("src");
        if source.is_dir() {
            rust_files(&source, &mut files)?;
        }
    }
    assert!(files.len() > 1_000, "read only {} files", files.len());
    let mut with_a_path = Vec::new();
    for file in files {
        let name = file.strip_prefix(&crates)?.display().to_string();
        if name != THE_PROGRAM && fs::read_to_string(&file)?.contains(PATH_AT_COMPILE_TIME) {
            with_a_path.push(name);
        }
    }
    assert!(
        with_a_path.is_empty(),
        "{with_a_path:?} contain the path of their checkout, so every new checkout compiles them \
         and the crates above them again. In a test use test_support::crate_dir()"
    );
    Ok(())
}
