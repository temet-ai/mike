use super::*;

#[test]
fn a_dialog_is_known_by_its_own_words_and_the_choices_under_them() {
    let screens = [
        (
            "\u{1b}[1mWARNING: Loading development channels\u{1b}[0m\n ❯ 1. I am using this for local development",
            DEVELOPMENT_CHANNELS,
        ),
        (
            "Is this a project you created or one you trust?\n❯ 1. Yes, I trust this folder\n  2. No, exit",
            FOLDER_TRUST,
        ),
        (
            "WARNING: Claude Code running in Bypass Permissions mode\n  1. No, exit\n❯ 2. Yes, I accept",
            BYPASS_WARNING,
        ),
        (
            "New MCP server found in .mcp.json: files\n❯ 1. Use this MCP server",
            MCP_SERVER,
        ),
        (
            "Bash command\n  git push\n│ Do you want to proceed?\n│ ❯ 1. Yes\n│   2. No",
            PERMISSION_PROMPT,
        ),
        ("Paste code here if prompted >", LOGIN),
    ];
    for (screen, dialog) in screens {
        assert_eq!(find(screen), Some(dialog), "{screen}");
    }
}

#[test]
fn ordinary_output_with_the_same_words_is_no_dialog() {
    let said = "The guide says: Do you want to proceed? Then it stops.\n\n>";
    assert_eq!(find(said), None);
    assert_eq!(find("Enable auto mode?\n1. Yes\n2. No\n"), None);
}

#[test]
fn the_dialog_lowest_on_the_screen_is_the_one_that_waits() {
    let screen = "Do you trust the files in this folder?\n1. Yes, proceed\n\nSelect login method:\n❯ 1. Account";
    assert_eq!(find(screen), Some(LOGIN));
}

#[test]
fn links_and_long_codes_are_taken_out_and_paths_stay() {
    let screen = "Open https://host/oauth?code=abc and paste sk0123456789abcdef0123456789 in /a/folder/with/a/long/name/12345";
    assert_eq!(
        without_secrets(screen),
        "Open [removed] and paste [removed] in /a/folder/with/a/long/name/12345"
    );
}
