use super::*;
use crate::client_tools::{MAIL_TOOLS, THREAD_TOOLS, announce};

async fn asked(id: &str) -> Result<Vec<&'static str>, StatusCode> {
    get_client_tools(Path(id.to_owned()), Query(WaitQuery { wait_ms: 0 }))
        .await
        .map(|Json(answer)| answer.groups)
}

#[tokio::test]
async fn client_tools_names_what_tether_announced_for_that_session_only() {
    let (with, without) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    announce(&with, &[THREAD_TOOLS, MAIL_TOOLS]);
    assert_eq!(asked(&with).await, Ok(vec![MAIL_TOOLS, THREAD_TOOLS]));
    assert_eq!(asked(&without).await, Ok(vec![]));
}

#[tokio::test]
async fn client_tools_non_uuid_session_is_400() {
    assert_eq!(asked("nope").await, Err(StatusCode::BAD_REQUEST));
}
