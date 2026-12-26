use super::{Pacing, agent_status, read_screen};
use crate::launch::herdr::cli::HerdrCli;

#[derive(Debug, PartialEq, Eq)]
pub enum Blocked {
    Cleared,
    Stays(String),
}

pub async fn wait_until_clear(cli: &HerdrCli, name: &str, pacing: Pacing) -> Blocked {
    for _ in 0..pacing.block_polls {
        match agent_status(cli, name).await.as_deref() {
            Some("blocked") => tokio::time::sleep(pacing.poll).await,
            Some(_) => return Blocked::Cleared,
            None => break,
        }
    }
    Blocked::Stays(describe(cli, name, pacing).await)
}

async fn describe(cli: &HerdrCli, name: &str, pacing: Pacing) -> String {
    let waited = pacing.block_polls;
    let screen = read_screen(cli, name).await;
    let decider = crate::llm::decisions::ambient::decider(super::blocked_jev::POINT);
    let found = match screen.as_deref() {
        Some(screen) => {
            super::blocked_jev::dialog(decider.as_ref(), &cli.inspect_url, screen).await
        }
        None => None,
    };
    match found {
        Some(dialog) => {
            let status = format!(
                "still blocked after {waited} checks by {}, which needs a person",
                dialog.name()
            );
            dialog.was_shown_in(&status).await;
            status
        }
        None => format!("still blocked after {waited} checks; the pane could not be read"),
    }
}

pub fn dialog_name(screen: &str) -> Option<String> {
    let signed = super::blocked_signatures::find(screen).and_then(super::blocked_jev::name_of);
    if let Some(name) = signed {
        return Some(name.to_owned());
    }
    let lines: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|l| l.chars().any(char::is_alphanumeric))
        .collect();
    let line = lines
        .iter()
        .find(|l| l.ends_with('?'))
        .or_else(|| lines.first())?;
    Some(format!("a dialog reading \"{line}\""))
}
