pub(super) fn reminder_spans(text: &str) -> Vec<(usize, usize)> {
    crate::wire::system_reminder::blocks(text)
        .iter()
        .map(|block| (block.start, block.end))
        .collect()
}

pub(super) fn offset_in_spans(spans: &[(usize, usize)], offset: usize) -> bool {
    spans
        .iter()
        .any(|&(start, end)| offset >= start && offset < end)
}

#[cfg(test)]
#[path = "search_reminders_tests.rs"]
mod search_reminders_tests;
