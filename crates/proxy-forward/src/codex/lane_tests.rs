use super::opens_lane;

#[test]
fn codex_paths_open_the_lane_as_soon_as_the_request_line_is_read() {
    for line in [
        "POST /codex/responses HTTP/1.1\r\n",
        "GET /codex/models?client_version=1 HTTP/1.1\r\nHost: x",
        "GET /codex HTTP/1.1\r\n",
        "GET /codex?x=1 HTTP/1.1\r\n",
    ] {
        assert!(opens_lane(line.as_bytes()), "{line:?}");
    }
}

#[test]
fn everything_else_stays_out_of_the_lane() {
    for line in [
        "POST /codex/responses HTTP/1.1",
        "GET / HTTP/1.1\r\n\r\n",
        "GET /codexes HTTP/1.1\r\n",
        "GET /other?next=/codex/ HTTP/1.1\r\n",
        "GET http://example.com/codex/responses HTTP/1.1\r\n",
        "CONNECT /codex/x HTTP/1.1\r\n",
        "\r\n",
    ] {
        assert!(!opens_lane(line.as_bytes()), "{line:?}");
    }
}
