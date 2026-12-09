use uuid::Uuid;

pub fn scratchpad_parent_session(cwd: &str) -> Option<Uuid> {
    let segments: Vec<&str> = cwd.split('/').collect();
    segments.windows(4).find_map(|window| {
        let owner = window[0].strip_prefix("claude-")?;
        let numeric = !owner.is_empty() && owner.bytes().all(|b| b.is_ascii_digit());
        if !numeric || window[3] != "scratchpad" {
            return None;
        }
        Uuid::parse_str(window[2]).ok()
    })
}

#[cfg(test)]
#[path = "session_parent_tests.rs"]
mod tests;
