use std::path::PathBuf;

#[path = "../build_identity.rs"]
mod build_identity;
#[path = "../mike/src/migrations_digest.rs"]
mod migrations_digest;

const MIGRATIONS_DIR: &str = "src/store/persistence/migrations";

fn main() {
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        return;
    };
    build_identity::emit_build_identity(&PathBuf::from(manifest_dir));
    if std::env::var_os("CARGO_FEATURE_TEST_SEAMS").is_some() {
        emit_migrations_digest();
    }
}

fn emit_migrations_digest() {
    println!("cargo:rerun-if-changed={MIGRATIONS_DIR}");
    match migrations_digest::digest_dir(std::path::Path::new(MIGRATIONS_DIR)) {
        Ok(digest) => println!("cargo::rustc-env=MIKE_MIGRATIONS_DIGEST={digest}"),
        Err(err) => panic!("cannot read the migrations in {MIGRATIONS_DIR}: {err}"),
    }
}
