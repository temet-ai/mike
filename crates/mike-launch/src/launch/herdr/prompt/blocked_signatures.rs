use super::blocked_jev::{
    BYPASS_WARNING, DEVELOPMENT_CHANNELS, FIRST_RUN, FOLDER_TRUST, LOGIN, MCP_SERVER,
    PERMISSION_PROMPT,
};

pub const VERSION: &str = "claude_code_2.1.316_to_2.1.358";
const LONG_WORD: usize = 24;

pub(super) const SIGNATURES: &[(&str, &str)] = &[
    ("Loading development channels", DEVELOPMENT_CHANNELS),
    ("Do you trust the files in this folder", FOLDER_TRUST),
    (
        "Is this a project you created or one you trust",
        FOLDER_TRUST,
    ),
    ("Yes, I trust this folder", FOLDER_TRUST),
    ("running in Bypass Permissions mode", BYPASS_WARNING),
    ("New MCP server found in", MCP_SERVER),
    ("new MCP servers found in", MCP_SERVER),
    ("Continue without using this MCP server", MCP_SERVER),
    ("Select login method", LOGIN),
    ("Paste code here if prompted", LOGIN),
    ("Choose the text style that looks best", FIRST_RUN),
    ("Do you want to proceed?", PERMISSION_PROMPT),
    ("Do you want to allow", PERMISSION_PROMPT),
    ("Do you want to make this edit", PERMISSION_PROMPT),
    ("Do you want to create", PERMISSION_PROMPT),
];

pub fn plain(screen: &str) -> String {
    let mut out = String::with_capacity(screen.len());
    let mut letters = screen.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            out.push(letter);
        } else if letters.next_if_eq(&'[').is_some() {
            for part in letters.by_ref() {
                if ('@'..='~').contains(&part) {
                    break;
                }
            }
        }
    }
    out
}

pub(super) fn is_choice(line: &str) -> bool {
    let line =
        line.trim_start_matches(|letter: char| letter.is_whitespace() || "│|".contains(letter));
    let pointed = line.starts_with('❯') || line.starts_with('›');
    let numbered = line
        .split_once('.')
        .is_some_and(|(number, _)| number.len() == 1 && number.bytes().all(|b| b.is_ascii_digit()));
    pointed || numbered
}

pub fn find(screen: &str) -> Option<&'static str> {
    let screen = plain(screen);
    let (at, dialog) = SIGNATURES
        .iter()
        .filter_map(|(phrase, dialog)| screen.rfind(phrase).map(|at| (at, *dialog)))
        .max_by_key(|(at, _)| *at)?;
    let line = screen[..at].rfind('\n').map_or(0, |end| end + 1);
    let waits = screen[line..].lines().any(is_choice) || dialog == LOGIN;
    waits.then_some(dialog)
}

pub fn without_signatures(screen: &str) -> String {
    plain(screen)
        .split('\n')
        .filter(|line| !SIGNATURES.iter().any(|(phrase, _)| line.contains(phrase)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_secret(word: &str) -> bool {
    word.contains("://")
        || (word.chars().count() >= LONG_WORD
            && word.bytes().any(|b| b.is_ascii_digit())
            && !word.contains('/'))
}

pub fn without_secrets(screen: &str) -> String {
    plain(screen)
        .split('\n')
        .map(|line| {
            line.split(' ')
                .map(|word| if is_secret(word) { "[removed]" } else { word })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
#[path = "blocked_signatures_tests.rs"]
mod tests;
