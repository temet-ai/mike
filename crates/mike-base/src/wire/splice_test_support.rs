use std::collections::BTreeMap;

use serde_json::value::RawValue;

use crate::wire::manifest::ByteRange;

pub fn locate_pointer(raw: &[u8], pointer: &str) -> Option<ByteRange> {
    let text = std::str::from_utf8(raw).ok()?;
    let base = text.as_ptr() as usize;
    let mut current: &str = serde_json::from_str::<&RawValue>(text).ok()?.get();
    for token in pointer.split('/').skip(1) {
        let token = token.replace("~1", "/").replace("~0", "~");
        let next: &RawValue = if current.starts_with('[') {
            let items: Vec<&RawValue> = serde_json::from_str(current).ok()?;
            items.get(token.parse::<usize>().ok()?)?
        } else {
            let members: BTreeMap<String, &RawValue> = serde_json::from_str(current).ok()?;
            members.get(&token)?
        };
        current = next.get();
    }
    let start = (current.as_ptr() as usize).checked_sub(base)?;
    Some(ByteRange {
        start,
        end: start + current.len(),
    })
}

fn outside<'a>(raw: &'a [u8], pointers: &[&str]) -> Vec<&'a [u8]> {
    let mut spans: Vec<ByteRange> = pointers
        .iter()
        .map(|pointer| {
            locate_pointer(raw, pointer)
                .unwrap_or_else(|| panic!("pointer {pointer} does not name a value in the body"))
        })
        .collect();
    spans.sort_by_key(|span| (span.start, span.end));
    let mut segments = Vec::with_capacity(spans.len() + 1);
    let mut cursor = 0usize;
    for span in spans {
        if span.start >= cursor {
            segments.push(&raw[cursor..span.start]);
        }
        cursor = cursor.max(span.end);
    }
    segments.push(&raw[cursor..]);
    segments
}

pub fn assert_changed_only_within(before: &[u8], after: &[u8], pointers: &[&str]) {
    assert!(
        outside(before, pointers) == outside(after, pointers),
        "bytes outside {pointers:?} changed:\nbefore: {}\nafter:  {}",
        String::from_utf8_lossy(before),
        String::from_utf8_lossy(after)
    );
}
