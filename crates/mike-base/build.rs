use std::path::PathBuf;

#[path = "../build_identity.rs"]
mod build_identity;
#[path = "../test_executable.rs"]
mod test_executable;

fn main() {
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        return;
    };
    build_identity::emit_build_identity(&PathBuf::from(manifest_dir));
    test_executable::main();
}
