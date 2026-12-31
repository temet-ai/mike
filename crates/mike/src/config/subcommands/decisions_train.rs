use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const START: &str = "nightly.sh";
const SERVICE: &str = "Library/LaunchAgents/ai.temet.mike.local-judge.plist";
const FOLDER: &str = ".local/share/mike/one-model";

macro_rules! packed {
    ($($name:literal),+ $(,)?) => {
        [$(($name, include_str!(concat!("../../../../../scripts/decisions/one_model/", $name)))),+]
    };
}

static SCRIPTS: &[(&str, &str)] = &packed![
    "fuse.py",
    "guard.sh",
    "live_first.py",
    "live_text.py",
    "nightly.sh",
    "pack.sh",
    "prepare.py",
    "reader_cases.py",
    "reader_engine.py",
    "reader_exam.py",
    "reader_model.py",
    "reader_night.sh",
    "reader_pack.sh",
    "reader_teach.py",
    "reader_train.py",
    "run.sh",
    "score.py",
    "scores.py",
    "serve.sh",
    "train.py",
];

fn unpack(into: &Path) -> Result<()> {
    std::fs::create_dir_all(into).with_context(|| format!("making {}", into.display()))?;
    for &(name, text) in SCRIPTS {
        let new = into.join(format!(".{name}.new"));
        std::fs::write(&new, text).with_context(|| format!("writing {name}"))?;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&new, into.join(name)).with_context(|| format!("writing {name}"))?;
    }
    Ok(())
}

fn folder_of_the_model(home: &Path) -> Option<PathBuf> {
    let folder = home.join(FOLDER);
    (home.join(SERVICE).is_file() && folder.is_dir()).then_some(folder)
}

pub fn run() -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
    let Some(folder) = folder_of_the_model(&home) else {
        println!("this machine does not serve the decision model");
        return Ok(());
    };
    let code = folder.join("code");
    unpack(&code)?;
    let stopped = std::process::Command::new("zsh")
        .arg(code.join(START))
        .env("MIKE_BIN", std::env::current_exe()?)
        .exec();
    Err(stopped).context("starting the training")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_script_the_night_runs_is_packed() -> Result<()> {
        let folder = tempfile::tempdir()?;
        unpack(folder.path())?;
        unpack(folder.path())?;
        assert!(folder.path().join("live_first.py").is_file());
        let named = SCRIPTS
            .iter()
            .flat_map(|(_, text)| text.split(|c: char| c.is_whitespace() || "\"();".contains(c)))
            .filter_map(|word| word.strip_prefix("$here/"));
        for name in named {
            assert!(folder.path().join(name).is_file(), "{name} is not packed");
        }
        assert_eq!(std::fs::read_dir(folder.path())?.count(), SCRIPTS.len());
        Ok(())
    }

    #[test]
    fn only_the_machine_that_serves_the_model_trains() -> Result<()> {
        let home = tempfile::tempdir()?;
        std::fs::create_dir_all(home.path().join(FOLDER))?;
        assert_eq!(folder_of_the_model(home.path()), None);
        let service = home.path().join(SERVICE);
        std::fs::create_dir_all(service.parent().context("a folder")?)?;
        std::fs::write(service, "")?;
        assert_eq!(
            folder_of_the_model(home.path()),
            Some(home.path().join(FOLDER))
        );
        Ok(())
    }
}
