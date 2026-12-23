use std::io::Write;
use std::path::Path;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::workspace::inside;

pub struct Capture {
    pub bytes: Vec<u8>,
    log: Option<std::fs::File>,
}

impl Capture {
    pub fn new(folder: &Path, log: Option<&Path>) -> Self {
        let log = log.and_then(|path| match inside::create(folder, path) {
            Ok(file) => Some(file),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "fleet: managed output log could not be opened");
                None
            }
        });
        Self {
            bytes: Vec::new(),
            log,
        }
    }

    pub fn append(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        if let Some(file) = &mut self.log
            && let Err(error) = file.write_all(bytes)
        {
            tracing::warn!(%error, "fleet: managed output log append failed");
            self.log = None;
        }
    }

    pub fn diagnostic(&mut self, text: &str) {
        if !self.bytes.is_empty() && !self.bytes.ends_with(b"\n") {
            self.append(b"\n");
        }
        self.append(text.as_bytes());
    }

    pub async fn drain(&mut self, output: &mut tokio::process::ChildStdout) -> bool {
        let mut buffer = [0u8; 16 * 1024];
        let drain = async {
            loop {
                match output.read(&mut buffer).await {
                    Ok(0) => return true,
                    Ok(count) => self.append(&buffer[..count]),
                    Err(error) => {
                        self.diagnostic(&format!("managed output read failed: {error}"));
                        return false;
                    }
                }
            }
        };
        match tokio::time::timeout(Duration::from_secs(1), drain).await {
            Ok(complete) => complete,
            Err(_) => {
                self.diagnostic("managed output drain timed out; an escaped descendant may still hold the pipe; captured bytes are retained");
                false
            }
        }
    }

    pub fn text(self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_log_that_is_a_link_is_left_alone_and_the_output_is_kept() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let slot = dir.path().join("slot");
        let outside = dir.path().join("outside.txt");
        std::fs::create_dir(&slot)?;
        std::fs::write(&outside, "kept")?;
        let log = slot.join("output.log");
        std::os::unix::fs::symlink(&outside, &log)?;
        let mut capture = Capture::new(&slot, Some(&log));
        capture.append(b"built");
        assert_eq!(std::fs::read_to_string(&outside)?, "kept");
        assert_eq!(capture.text(), "built");

        std::fs::remove_file(&log)?;
        Capture::new(&slot, Some(&log)).append(b"built");
        assert_eq!(std::fs::read_to_string(&log)?, "built");
        Ok(())
    }
}
