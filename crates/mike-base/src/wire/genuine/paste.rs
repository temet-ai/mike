use super::markers::{INTERRUPTED_BY_USER, MID_TURN_NOTICE};

const OPEN: &str = "<pasted_content";
const CLOSE: &str = "</pasted_content";

pub fn unwrapped(message: &str) -> &str {
    let said = message
        .split_once(MID_TURN_NOTICE)
        .map_or(message, |(said, _)| said);
    let said = after_interruptions(said);
    whole_paste(said).unwrap_or(said)
}

fn after_interruptions(text: &str) -> &str {
    let mut rest = text.trim();
    while let Some((_, after)) = rest
        .strip_prefix(INTERRUPTED_BY_USER)
        .and_then(|marker| marker.split_once(']'))
    {
        rest = after.trim();
    }
    rest
}

fn whole_paste(text: &str) -> Option<&str> {
    let (_, inside) = text.strip_prefix(OPEN)?.split_once('>')?;
    let (inside, closing) = inside.split_once(CLOSE)?;
    let (_, after) = closing.split_once('>')?;
    after.trim().is_empty().then_some(inside)
}
