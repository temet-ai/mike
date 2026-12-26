use super::*;

fn sent(path: &str, headers: &[(&str, &str)]) -> Result<Request<Bytes>, http::Error> {
    headers
        .iter()
        .fold(Request::builder().uri(path), |request, (name, value)| {
            request.header(*name, *value)
        })
        .body(Bytes::from_static(b"{}"))
}

#[test]
fn a_chatgpt_login_goes_to_chatgpt_and_anything_else_to_the_api() -> anyhow::Result<()> {
    let login = sent(
        "/codex/pid/42/responses",
        &[("chatgpt-account-id", "a"), ("authorization", "Bearer t")],
    )?;
    let api = model_api(login.headers());
    assert_eq!(api.host, "chatgpt.com");
    assert_eq!(
        direct_request(&login, api)?.uri(),
        "/backend-api/codex/responses"
    );

    let key = sent(
        "/codex/models?client_version=1",
        &[("authorization", "Bearer sk")],
    )?;
    let api = model_api(key.headers());
    assert_eq!(api.host, "api.openai.com");
    assert_eq!(
        direct_request(&key, api)?.uri(),
        "/v1/models?client_version=1"
    );
    Ok(())
}

#[test]
fn headers_meant_for_mike_do_not_go_to_openai() -> anyhow::Result<()> {
    let request = sent(
        "/codex/responses",
        &[
            ("x-mike-codex-home", "/home/a/.codex"),
            ("X-Mike-Other", "1"),
            ("session-id", "s"),
        ],
    )?;
    let direct = direct_request(&request, &OPENAI)?;
    assert_eq!(direct.headers().len(), 1);
    assert!(direct.headers().contains_key("session-id"));
    assert_eq!(direct.body(), request.body());
    Ok(())
}

#[tokio::test]
async fn a_path_that_names_its_client_is_sent_as_it_came() -> anyhow::Result<()> {
    let launched = sent("/codex/launch/u/responses", &[])?;
    let kept = naming_client(launched, std::future::ready(Some(42))).await;
    assert_eq!(kept.uri(), "/codex/launch/u/responses");

    let unnamed = naming_client(sent("/codex/responses", &[])?, std::future::ready(None)).await;
    assert_eq!(unnamed.uri(), "/codex/responses");

    let named = naming_client(sent("/codex/responses", &[])?, std::future::ready(Some(42))).await;
    assert_eq!(named.uri(), "/codex/pid/42/responses");
    Ok(())
}

#[test]
fn only_a_marked_503_counts_as_not_sent() -> anyhow::Result<()> {
    let answer = |status: StatusCode, marked: bool| -> anyhow::Result<Response<ResponseBody>> {
        let mut answer = with_body(status, "text/plain", "");
        if marked {
            answer.headers_mut().insert(
                CAPTURE_UNAVAILABLE_HEADER,
                http::HeaderValue::from_static("1"),
            );
        }
        Ok(answer)
    };
    assert!(refused_before_upstream(&answer(
        StatusCode::SERVICE_UNAVAILABLE,
        true
    )?));
    assert!(!refused_before_upstream(&answer(
        StatusCode::SERVICE_UNAVAILABLE,
        false
    )?));
    assert!(!refused_before_upstream(&answer(
        StatusCode::BAD_GATEWAY,
        true
    )?));
    Ok(())
}
