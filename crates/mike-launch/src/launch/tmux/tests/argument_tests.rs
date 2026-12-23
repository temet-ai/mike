use super::FakeTmux;
use crate::launch::tmux::cli::{DEFAULT_TIMEOUT, TmuxCli, literal};
use crate::launch::tmux::validate::new_session;

#[test]
fn literal_doubles_every_run_of_marks_tmux_would_shorten_and_no_other() {
    for (text, given) in [
        ("plain", "plain"),
        ("a#b", "a##b"),
        ("a##b", "a####b"),
        ("a#(b)", "a##(b)"),
        ("a#{b}#", "a##{b}##"),
        ("a#[b]", "a#[b]"),
        ("a##[b]#c", "a##[b]##c"),
    ] {
        assert_eq!(literal(text), given);
    }
}

#[tokio::test]
async fn new_session_folder_with_a_mark_reaches_tmux_as_plain_text() {
    let fake = FakeTmux::new();
    fake.answer("new-session", "");

    let made = new_session(&TmuxCli::new(fake.bin()), "probe", "/tmp/#(folder)").await;

    assert!(made.passed);
    assert_eq!(
        fake.calls(),
        vec![["new-session", "-d", "-s", "probe", "-c", "/tmp/##(folder)"].map(str::to_owned)]
    );
}

#[tokio::test]
async fn run_ok_argument_ending_in_a_semicolon_reaches_tmux_as_text() -> anyhow::Result<()> {
    let fake = FakeTmux::new();
    fake.answer("set-buffer", "");
    let args = ["set-buffer", "--", "echo; done;", "a\\;", "b;c"].map(str::to_owned);

    TmuxCli::new(fake.bin())
        .run_ok(&args, DEFAULT_TIMEOUT)
        .await?;

    assert_eq!(
        fake.calls(),
        vec![["set-buffer", "--", "echo; done\\;", "a\\\\;", "b;c"].map(str::to_owned)]
    );
    Ok(())
}
