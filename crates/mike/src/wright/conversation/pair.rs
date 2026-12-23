use std::process::{Command, Stdio};

use anyhow::Context as _;
use clap::Args;

use super::notice::PAGE_URL;
use super::token;

const OPENED: &str = "The Wright page is opening in your browser. If it does not, run `mike wright pair` and open the address it prints.";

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

fn pair_with(
    pair: &PairArgs,
    token: &str,
    open: impl FnOnce(&str) -> anyhow::Result<()>,
) -> anyhow::Result<String> {
    let url = pair_url(token);
    if pair.open {
        open(&url)?;
        Ok(OPENED.to_owned())
    } else {
        Ok(url)
    }
}

pub fn run(pair: &PairArgs) -> anyhow::Result<()> {
    let path = token::default_path().map_err(anyhow::Error::msg)?;
    let token = token::ensure(&path)
        .with_context(|| format!("cannot read or create {}", path.display()))?;
    println!("{}", pair_with(pair, token.expose(), open_in_browser)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn pair_with_open_gives_the_token_to_the_browser_and_prints_none_of_it() -> anyhow::Result<()> {
        let opened = RefCell::new(Vec::new());
        let printed = pair_with(&PairArgs { open: true }, "t0ken", |url| {
            opened.borrow_mut().push(url.to_owned());
            Ok(())
        })?;
        assert!(!printed.contains("t0ken"), "{printed}");
        assert_eq!(opened.into_inner(), [pair_url("t0ken")]);
        Ok(())
    }

    #[test]
    fn pair_with_no_browser_prints_the_address_with_the_token() -> anyhow::Result<()> {
        let printed = pair_with(&PairArgs { open: false }, "t0ken", |_| {
            anyhow::bail!("no browser was asked for")
        })?;
        assert_eq!(printed, pair_url("t0ken"));
        Ok(())
    }
}
