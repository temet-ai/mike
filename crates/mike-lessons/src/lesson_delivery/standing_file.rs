use super::STANDING_HEADING;
use super::held::{find, tag_at};

const PREAMBLE_LINES: usize = 4;

pub fn standing_file_ids(body: &[u8]) -> Vec<i64> {
    let heading = STANDING_HEADING.as_bytes();
    let mut ids = Vec::new();
    let mut from = 0;
    while let Some(offset) = find(body.get(from..).unwrap_or_default(), heading) {
        let after_heading = from + offset + heading.len();
        from = after_heading;
        let Some(first_tag) =
            line_start_at(body, after_heading).and_then(|at| first_tag_line(body, at))
        else {
            continue;
        };
        collect_tag_lines(body, first_tag, &mut ids);
    }
    ids
}

fn first_tag_line(body: &[u8], start: usize) -> Option<usize> {
    let mut line = start;
    for _ in 0..=PREAMBLE_LINES {
        if tag_at(body, line).is_some() {
            return Some(line);
        }
        line = next_line_start(body, line)?;
    }
    None
}

fn collect_tag_lines(body: &[u8], first: usize, ids: &mut Vec<i64>) {
    let mut line = Some(first);
    while let Some(start) = line {
        let Some((id, end)) = tag_at(body, start) else {
            break;
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
        line = next_line_start(body, end);
    }
}

fn line_start_at(body: &[u8], at: usize) -> Option<usize> {
    match (body.get(at), body.get(at + 1)) {
        (Some(b'\\'), Some(b'n')) => Some(at + 2),
        (Some(b'\n'), _) => Some(at + 1),
        _ => None,
    }
}

fn next_line_start(body: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(byte) = body.get(at) {
        match byte {
            b'\\' => {
                if body.get(at + 1) == Some(&b'n') {
                    return Some(at + 2);
                }
                at += 2;
            }
            b'\n' => return Some(at + 1),
            b'"' => return None,
            _ => at += 1,
        }
    }
    None
}

#[cfg(test)]
#[path = "standing_file_tests.rs"]
mod standing_file_tests;
