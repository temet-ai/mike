#[path = "../../../query_files.rs"]
mod query_files;

use std::fs;
use std::path::{Path, PathBuf};

fn queries(crate_folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let source = crate_folder.join("src");
    if !source.is_dir() {
        return Ok(Vec::new());
    }
    let mut found = query_files::sources(&source)?;
    found.retain(|file| file.extension().is_some_and(|extension| extension == "sql"));
    Ok(found)
}

fn builds_with_its_queries(crate_folder: &Path) -> bool {
    let read = |name: &str| fs::read_to_string(crate_folder.join(name)).unwrap_or_default();
    let digests_them = read("Cargo.toml").contains("build = \"../query_files.rs\"")
        || read("build.rs").contains("query_files::main();");
    digests_them
        && read("src/lib.rs").contains("include!(concat!(env!(\"OUT_DIR\"), \"/query_files.rs\"));")
}

#[test]
fn crates_with_query_files_all_make_them_inputs_of_the_build() -> anyhow::Result<()> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut left_out = Vec::new();
    for entry in fs::read_dir(crates)? {
        let folder = entry?.path();
        if !queries(&folder)?.is_empty() && !builds_with_its_queries(&folder) {
            left_out.push(folder);
        }
    }
    assert!(
        left_out.is_empty(),
        "set build = \"../query_files.rs\" in Cargo.toml, and include OUT_DIR's query_files.rs in src/lib.rs, of {left_out:?}"
    );
    Ok(())
}

#[test]
fn digest_changes_with_a_query_and_not_with_code_or_a_migration() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let write = |name: &str, text: &str| {
        let file = folder.path().join(name);
        fs::create_dir_all(file.parent().unwrap_or(folder.path()))?;
        fs::write(file, text)
    };
    let digest = || query_files::digest(&query_files::sources(folder.path())?);
    write("store/insert.sql", "INSERT INTO a VALUES (1)")?;
    write("store/mod.rs", "pub mod rows;")?;
    write("store/migrations/1_first.sql", "CREATE TABLE a (b int)")?;
    let before = digest()?;

    write("store/mod.rs", "pub mod rows; pub mod reads;")?;
    write("store/migrations/2_second.sql", "ALTER TABLE a ADD c int")?;
    assert_eq!(digest()?, before);

    write("store/insert.sql", "INSERT INTO a VALUES (2)")?;
    let changed = digest()?;
    assert_ne!(changed, before);
    write("store/delete.sql", "DELETE FROM a")?;
    assert_ne!(digest()?, changed);
    Ok(())
}

#[test]
fn build_script_reads_this_crates_files() {
    query_files::main();
}
