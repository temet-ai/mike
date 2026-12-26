use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::launch::stepped_clock::step_clock_between_children;
use crate::launch::test_programs;

const WAIT_STEP: Duration = Duration::from_secs(1);

struct Fixture {
    root: tempfile::TempDir,
    cli: HerdrCli,
    args: Vec<String>,
}

impl Fixture {
    fn new(mode: &str) -> anyhow::Result<Self> {
        let root = tempfile::tempdir()?;
        let binary = root.path().join("fixture-herdr");
        test_programs::link("guarded-herdr", &binary)?;
        std::fs::write(root.path().join("mode"), mode)?;
        std::fs::write(root.path().join("probes"), "0")?;
        let directory = root.path().join("guard's directory");
        std::fs::create_dir(&directory)?;
        std::fs::write(directory.join("activate"), "export MIKE_FIXTURE_ACTIVE=1\n")?;
        let settings = json!({"env": {
            "MIKE_FLEET_BROWSER_GUARD": "1",
            "MIKE_FLEET_BROWSER_GUARD_BIN": directory,
        }});
        Ok(Self {
            root,
            cli: HerdrCli::new(binary),
            args: vec!["--settings".into(), settings.to_string()],
        })
    }

    async fn run(&self) -> Result<(), LaunchError> {
        prepare_with_wait(
            &self.cli,
            &self.args,
            "w1:p1",
            Duration::from_secs(5),
            Duration::from_millis(5),
        )
        .await
    }

    async fn run_until_the_wait_ends(&self) -> Result<(), LaunchError> {
        step_clock_between_children(WAIT_STEP, self.run()).await
    }

    fn calls(&self) -> anyhow::Result<Vec<String>> {
        Ok(std::fs::read_to_string(self.root.path().join("calls"))?
            .lines()
            .map(str::to_string)
            .collect())
    }

    fn receipt_directories(&self) -> anyhow::Result<Vec<PathBuf>> {
        Ok(
            std::fs::read_dir(self.root.path().join("guard's directory"))?
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect(),
        )
    }
}

pub async fn activation_waits_for_exact_receipt_and_submits_only_once() -> anyhow::Result<()> {
    for mode in ["success", "delayed", "delayed-prompt"] {
        let fixture = Fixture::new(mode)?;
        fixture.run().await?;
        let calls = fixture.calls()?;
        assert_eq!(calls.iter().filter(|call| *call == "pane run").count(), 1);
        assert_eq!(calls.last().map(String::as_str), Some("pane run"));
        if mode == "delayed-prompt" {
            assert_eq!(
                calls
                    .iter()
                    .filter(|call| *call == "pane process-info")
                    .count(),
                3
            );
        }
        assert!(fixture.receipt_directories()?.is_empty());
    }
    Ok(())
}

pub async fn missing_or_mismatched_activation_refuses_without_starting_an_agent()
-> anyhow::Result<()> {
    for mode in ["missing", "mismatch", "uncertain"] {
        let fixture = Fixture::new(mode)?;
        assert!(fixture.run_until_the_wait_ends().await.is_err());
        let calls = fixture.calls()?;
        assert_eq!(calls.iter().filter(|call| *call == "pane run").count(), 1);
        assert!(!calls.iter().any(|call| call == "agent start"));
        assert!(fixture.receipt_directories()?.is_empty());
    }
    Ok(())
}

pub async fn busy_prompt_times_out_without_submitting_activation() -> anyhow::Result<()> {
    let fixture = Fixture::new("busy")?;
    assert!(fixture.run_until_the_wait_ends().await.is_err());
    assert!(
        fixture
            .calls()?
            .iter()
            .all(|call| call == "pane process-info")
    );
    assert!(fixture.receipt_directories()?.is_empty());
    Ok(())
}

pub async fn ordinary_launches_never_call_the_backend_for_browser_setup() -> anyhow::Result<()> {
    let fixture = Fixture::new("success")?;
    prepare(&fixture.cli, &[], "w1:p1").await?;
    assert!(!fixture.root.path().join("calls").exists());
    Ok(())
}

pub fn receipt_io_failures_and_nonmatching_content_are_not_success() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    assert!(Receipt::new(&root.path().join("missing")).is_err());
    let receipt = Receipt::new(root.path())?;
    assert!(!receipt.ready()?);
    let ready = receipt.directory.path().join("ready");
    std::fs::write(&ready, "different nonce")?;
    assert!(receipt.ready().is_err());
    std::fs::remove_file(&ready)?;
    std::fs::create_dir(&ready)?;
    assert!(receipt.ready().is_err());
    Ok(())
}
