use super::*;

fn decode<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> Vec<(String, String)> {
    let mut decoder = SseDecoder::default();
    chunks
        .into_iter()
        .flat_map(|chunk| decoder.push(chunk))
        .map(|event| (event.event, event.data))
        .collect()
}

fn events(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(event, data)| ((*event).to_owned(), (*data).to_owned()))
        .collect()
}

/// Reads `stream` whole, one byte at a time, and cut in two at every place.
fn assert_decodes(stream: &str, expected: &[(&str, &str)]) {
    let bytes = stream.as_bytes();
    let expected = events(expected);
    assert_eq!(decode([bytes]), expected, "whole: {stream:?}");
    assert_eq!(decode(bytes.chunks(1)), expected, "by byte: {stream:?}");
    for cut in 0..=bytes.len() {
        let (head, tail) = bytes.split_at(cut);
        assert_eq!(decode([head, tail]), expected, "cut at {cut}: {stream:?}");
    }
}

#[test]
fn a_leading_byte_order_mark_is_skipped() {
    assert_decodes("\u{feff}data: a\n\n", &[("message", "a")]);
    assert_decodes("\u{feff}\ndata: a\n\n", &[("message", "a")]);
    assert_decodes("\u{feff}", &[]);
}

#[test]
fn a_byte_order_mark_after_the_start_is_text() {
    assert_decodes(
        "data: \u{feff}a\n\n\u{feff}data: b\n\n",
        &[("message", "\u{feff}a")],
    );
}

#[test]
fn every_line_end_ends_a_line() {
    let expected = [("ping", "a\nb"), ("message", "c")];
    for end in ["\n", "\r", "\r\n"] {
        let stream = ["event: ping", "data: a", "data: b", "", "data: c", "", ""].join(end);
        assert_decodes(&stream, &expected);
    }
}

#[test]
fn characters_cut_between_chunks_arrive_whole() {
    assert_decodes(
        "data: h\u{e9}llo \u{1f44d}\n\n",
        &[("message", "h\u{e9}llo \u{1f44d}")],
    );
}

#[test]
fn comments_and_other_fields_are_ignored() {
    assert_decodes(
        ": hello\nid: 1\nretry: 5\nother: x\ndata: a\n\n",
        &[("message", "a")],
    );
}

#[test]
fn only_one_space_after_the_colon_is_dropped() {
    assert_decodes(
        "data:a\n\ndata:  b\n\ndata: c: d\n\n",
        &[("message", "a"), ("message", " b"), ("message", "c: d")],
    );
}

#[test]
fn data_without_a_value_is_an_empty_line() {
    assert_decodes(
        "data\n\ndata\ndata\n\n",
        &[("message", ""), ("message", "\n")],
    );
}

#[test]
fn an_event_without_data_is_dropped_with_its_name() {
    assert_decodes("event: ping\n\ndata: a\n\n", &[("message", "a")]);
}

#[test]
fn an_event_the_stream_does_not_finish_is_dropped() {
    assert_decodes("data: a\n\ndata: b\n", &[("message", "a")]);
}

#[test]
fn bytes_that_are_not_text_do_not_stop_the_stream() {
    let stream: &[u8] = b"data: \xff\n\ndata: b\n\n";
    assert_eq!(
        decode([stream]),
        events(&[("message", "\u{fffd}"), ("message", "b")])
    );
}
