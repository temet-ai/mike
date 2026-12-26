use std::path::Path;

const FOLDER: &str = "../mike-launch/src/launch/test_programs";

pub fn link(program: &str, at: &Path) -> std::io::Result<()> {
    let program = crate::test_paths::crate_dir()
        .join(FOLDER)
        .join(program)
        .canonicalize()?;
    std::os::unix::fs::symlink(program, at)
}
