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
            *items.get(token.parse::<usize>().ok()?)?
        } else {
            let members: BTreeMap<String, &RawValue> = serde_json::from_str(current).ok()?;
            *members.get(&token)?
        };
        current = next.get();
    }
    let start = (current.as_ptr() as usize).checked_sub(base)?;
    Some(ByteRange {
        start,
        end: start + current.len(),
    })
}

pub fn assert_changed_only_within(before: &[u8], after: &[u8], pointers: &[&str]) {
    let mut spans: Vec<ByteRange> = pointers
        .iter()
        .map(|pointer| {
            locate_pointer(before, pointer)
                .unwrap_or_else(|| panic!("pointer {pointer} does not name a value in the body"))
        })
        .collect();
    spans.sort_by_key(|span| span.start);
    let mut segments: Vec<&[u8]> = Vec::with_capacity(spans.len() + 1);
    let mut cursor = 0usize;
    for span in &spans {
        if span.start >= cursor {
            segments.push(&before[cursor..span.start]);
        }
        cursor = cursor.max(span.end);
    }
    segments.push(&before[cursor..]);

    let (head, tail) = (segments[0], segments[segments.len() - 1]);
    assert!(
        after.starts_with(head),
        "bytes before {pointers:?} changed:\nbefore: {}\nafter:  {}",
        String::from_utf8_lossy(before),
        String::from_utf8_lossy(after)
    );
    assert!(
        after.len() >= head.len() + tail.len() && after.ends_with(tail),
        "bytes after {pointers:?} changed:\nbefore: {}\nafter:  {}",
        String::from_utf8_lossy(before),
        String::from_utf8_lossy(after)
    );
    let mut rest = &after[head.len()..after.len() - tail.len()];
    for segment in segments[1..segments.len() - 1]
        .iter()
        .filter(|segment| !segment.is_empty())
    {
        let found = rest
            .windows(segment.len())
            .position(|window| window == *segment)
            .unwrap_or_else(|| {
                panic!(
                    "bytes between {pointers:?} changed: {:?} missing from {}",
                    String::from_utf8_lossy(segment),
                    String::from_utf8_lossy(after)
                )
            });
        rest = &rest[found + segment.len()..];
    }
}
