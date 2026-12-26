pub mod fake;

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use mike_codex::{ApprovalPolicy, SandboxMode, SeatOptions, ThreadPolicy};

pub struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> anyhow::Result<Self> {
        let root = tempfile::tempdir()?;
        let program = std::env::var_os("CARGO_MANIFEST_DIR")
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
            .join("tests/support/fake-codex");
        symlink(std::env::current_exe()?, root.path().join("server"))?;
        symlink(program.canonicalize()?, root.path().join("fake-codex"))?;
        Ok(Self { root })
    }

    pub fn options(&self) -> SeatOptions {
        SeatOptions {
            program: self.root.path().join("fake-codex"),
            cwd: self.root.path().to_path_buf(),
            codex_home: self.root.path().join("home"),
            model: Some("fixture-model".into()),
            effort: Some("high".into()),
            developer_instructions: "fixture contract".into(),
            policy: ThreadPolicy {
                sandbox: SandboxMode::WorkspaceWrite,
                approval: ApprovalPolicy::Never,
            },
            mcp: None,
        }
    }
}
