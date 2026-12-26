use std::os::unix::fs::symlink;
use std::path::PathBuf;

pub const LOGGED_IN_SCRIPT: &str = "logged-in";
pub const LOGGED_OUT_SCRIPT: &str = "logged-out";
pub const LOGIN_URL: &str = "https://claude.com/oauth/authorize?code=abc";
pub const LOGIN_SUCCEEDS_ON_ANY_CODE_SCRIPT: &str = "accept";
pub const LOGIN_FAILS_ON_ANY_CODE_SCRIPT: &str = "reject";
pub const LOGIN_HANGS_SCRIPT: &str = "hang";
pub const LOGOUT_OK_SCRIPT: &str = "logout";
pub const LOGOUT_FAILS_SCRIPT: &str = "logout-error";

pub struct FakeCli {
    dir: tempfile::TempDir,
}

impl FakeCli {
    pub fn new(script: &str) -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let program = crate::test_paths::crate_dir().join("src/anthropic_cli/tests/fake-auth");
        std::fs::write(dir.path().join("mode"), format!("{script}\n"))?;
        symlink(program.canonicalize()?, dir.path().join("claude"))?;
        Ok(Self { dir })
    }

    pub fn bin(&self) -> PathBuf {
        self.dir.path().join("claude")
    }
}
