#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests assert on fixtures they built themselves; a broken fixture must fail loudly"
)]

use std::path::PathBuf;
use std::time::Duration;

use crate::launch::terminal::TerminalTimeouts;
use crate::launch::test_programs;

pub fn fast_timeouts() -> TerminalTimeouts {
    TerminalTimeouts {
        window: Duration::from_millis(300),
        window_poll: Duration::from_millis(20),
        child_pid: Duration::from_millis(150),
        marker: Duration::from_millis(300),
        self_close: Duration::from_millis(1200),
        forced_close: Duration::from_millis(300),
    }
}

pub struct FakeTerminalHost {
    dir: tempfile::TempDir,
}

impl FakeTerminalHost {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for program in ["xdg-terminal-exec", "hyprctl"] {
            test_programs::link(program, &dir.path().join(program)).unwrap();
        }
        Self { dir }
    }

    pub fn xdg_bin(&self) -> PathBuf {
        self.dir.path().join("xdg-terminal-exec")
    }

    pub fn hypr_bin(&self) -> PathBuf {
        self.dir.path().join("hyprctl")
    }

    pub fn fail_print_id(&self, message: &str) -> &Self {
        std::fs::write(self.dir.path().join("print_id.fail"), message).unwrap();
        self
    }

    pub fn fail_version(&self, message: &str) -> &Self {
        std::fs::write(self.dir.path().join("version.fail"), message).unwrap();
        self
    }

    pub fn make_clients_report_no_windows(&self) -> &Self {
        std::fs::write(self.dir.path().join("clients.empty"), "").unwrap();
        self
    }

    pub fn windows(&self) -> Vec<(u32, String)> {
        let log = std::fs::read_to_string(self.dir.path().join("windows.log")).unwrap_or_default();
        log.lines()
            .filter_map(|line| {
                let (pid, app_id) = line.split_once(' ')?;
                Some((pid.parse().ok()?, app_id.to_string()))
            })
            .collect()
    }
}
