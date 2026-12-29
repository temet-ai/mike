use std::path::Path;
use std::sync::{Mutex, PoisonError};

static POINTED_AT: Mutex<Option<String>> = Mutex::new(None);

pub struct BinEnv {
    prior: Option<String>,
}

fn swap(bin: Option<String>) -> Option<String> {
    let mut slot = POINTED_AT.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::replace(&mut *slot, bin)
}

pub(super) fn pointed_at() -> Option<String> {
    POINTED_AT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

impl BinEnv {
    pub fn point_at(bin: &Path) -> Self {
        Self {
            prior: swap(Some(bin.display().to_string())),
        }
    }
}

impl Drop for BinEnv {
    fn drop(&mut self) {
        swap(self.prior.take());
    }
}

pub const REFUSED_403: &str = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":403,"result":"Claude Code can't use your Claude subscription, usually because your plan has ended or a payment is past due · Pay or renew at https://claude.ai/settings/billing (if you just paid, try again shortly)"}"#;
pub const LIMITED_429: &str = r#"{"type":"result","is_error":true,"api_error_status":429,"result":"You've hit your weekly limit"}"#;

pub enum Exit {
    Failure,
    Success,
}

pub struct FakeClaude {
    dir: tempfile::TempDir,
    _bin: BinEnv,
}

impl FakeClaude {
    pub fn failing(reply: &str) -> std::io::Result<Self> {
        let dir = tempfile::tempdir()?;
        let program =
            crate::test_paths::crate_dir().join("../mike-base/src/llm/claude/fake-claude");
        let bin = dir.path().join("claude");
        std::os::unix::fs::symlink(program.canonicalize()?, &bin)?;
        let fake = Self {
            _bin: BinEnv::point_at(&bin),
            dir,
        };
        fake.reply(Exit::Failure, reply)?;
        Ok(fake)
    }

    pub fn reply(&self, exit: Exit, text: &str) -> std::io::Result<()> {
        let mode = match exit {
            Exit::Failure => "limited",
            Exit::Success => "counted",
        };
        std::fs::write(self.dir.path().join("mode"), format!("{mode}\n"))?;
        std::fs::write(self.dir.path().join("reply"), format!("{text}\n"))
    }

    pub fn starts(&self) -> usize {
        std::fs::read_to_string(self.dir.path().join("calls"))
            .map_or(0, |calls| calls.lines().count())
    }
}
