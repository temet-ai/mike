use super::{TextSpan, conversation_ranges};

fn spans(all: &[(&str, usize, usize)]) -> Vec<TextSpan> {
    all.iter()
        .map(|(origin, start, end)| TextSpan {
            origin: (*origin).to_owned(),
            start: *start,
            end: *end,
            first_request_id: 1,
            last_request_id: 1,
        })
        .collect()
}

#[test]
fn conversation_ranges_without_spans_are_the_whole_text() {
    assert_eq!(conversation_ranges(9, &[]), vec![(0, 9)]);
    assert_eq!(conversation_ranges(0, &[]), Vec::new());
}

#[test]
fn conversation_ranges_keep_the_gap_around_a_side_request_that_left_no_text() {
    let spans = spans(&[
        ("primary", 0, 5),
        ("advisor_sidecar", 5, 5),
        ("primary", 7, 11),
        ("monitor_sidecar", 11, 11),
    ]);
    assert_eq!(conversation_ranges(11, &spans), vec![(0, 5), (5, 11)]);
}

#[test]
fn conversation_ranges_cut_out_a_side_request_stored_in_the_text() {
    let spans = spans(&[
        ("primary", 0, 5),
        ("advisor_sidecar", 5, 11),
        ("primary", 11, 15),
        ("monitor_sidecar", 15, 21),
    ]);
    assert_eq!(conversation_ranges(21, &spans), vec![(0, 5), (11, 15)]);
}

#[test]
fn conversation_ranges_stop_where_the_text_ends() {
    let spans = spans(&[("primary", 0, 5), ("monitor_sidecar", 5, 11)]);
    assert_eq!(conversation_ranges(5, &spans), vec![(0, 5)]);
    assert_eq!(conversation_ranges(3, &spans), vec![(0, 3)]);
}
