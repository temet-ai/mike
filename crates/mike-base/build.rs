use std::path::PathBuf;

#[path = "../build_identity.rs"]
mod build_identity;
#[path = "../query_files.rs"]
mod query_files;

fn main() {
    query_files::main();
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        return;
    };
    build_identity::emit_build_identity(&PathBuf::from(manifest_dir));
}
