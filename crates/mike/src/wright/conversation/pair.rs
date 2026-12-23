use std::io::Write as _;
use std::process::{Command, Stdio};

use anyhow::Context as _;
use clap::Args;

use super::notice::PAGE_URL;
use super::token;

const OPENED: &str = "The Wright page is opening in your browser. If it does not, run `mike wright pair` and open the address it shows.";
const TERMINAL: &str = "/dev/tty";
const NO_TERMINAL: &str = "the address holds the operator token, so it is shown on a terminal only; run `mike wright pair` in one, or use `--open`";

#[derive(Debug, Clone, Args)]
pub struct PairArgs {
    #[arg(long)]
    pub open: bool,
}

pub(crate) fn pair_url(token: &str) -> String {
    format!("{PAGE_URL}#pair={token}")
}

fn open_in_browser(url: &str) -> anyhow::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("could not start {program} to open the Wright page"))?;
    Ok(())
}

fn show_on_terminal(url: &str) -> anyhow::Result<()> {
    let mut terminal = std::fs::OpenOptions::new()
        .write(true)
        .open(TERMINAL)
        .context(NO_TERMINAL)?;
    writeln!(terminal, "{url}").context(NO_TERMINAL)
}

pub fn run(pair: &PairArgs) -> anyhow::Result<()> {
    let path = token::default_path().map_err(anyhow::Error::msg)?;
    let token = token::ensure(&path)
        .with_context(|| format!("cannot read or create {}", path.display()))?;
    let url = pair_url(token.expose());
    if pair.open {
        open_in_browser(&url)?;
        println!("{OPENED}");
        Ok(())
    } else {
        show_on_terminal(&url)
    }
}
