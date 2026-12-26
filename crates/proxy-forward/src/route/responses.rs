use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};

pub type ResponseBody = BoxBody<Bytes, hyper::Error>;

pub(super) fn empty_body() -> ResponseBody {
    Full::new(Bytes::new())
        .map_err(|never: std::convert::Infallible| match never {})
        .boxed()
}

pub(super) fn payload_too_large(max_body_bytes: usize) -> Response<ResponseBody> {
    with_body(
        StatusCode::PAYLOAD_TOO_LARGE,
        "text/plain",
        format!("request body exceeds the maximum buffered size of {max_body_bytes} bytes"),
    )
}

pub(super) fn bad_gateway(msg: &str) -> Response<ResponseBody> {
    with_body(StatusCode::BAD_GATEWAY, "text/plain", msg.to_string())
}

pub(super) fn with_body(
    status: StatusCode,
    content_type: &'static str,
    text: impl Into<Bytes>,
) -> Response<ResponseBody> {
    let body = Full::new(text.into())
        .map_err(|never: std::convert::Infallible| match never {})
        .boxed();
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, content_type)
        .body(body)
        .unwrap_or_else(|_| Response::new(empty_body()))
}
