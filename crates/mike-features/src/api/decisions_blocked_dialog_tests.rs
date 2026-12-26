use clap::Parser;

use super::*;
use crate::config::ProxyConfig;
use crate::config::load::CliOverrides;

fn parse(args: &[&str]) -> anyhow::Result<ProxyConfig> {
    let overrides = CliOverrides::try_parse_from(args)?;
    crate::config::load::load_with(overrides, &crate::environment::MapEnvironment::isolated())
}

#[test]
fn answer_without_applying_reports_the_layer_off() {
    let attempt = uuid::Uuid::new_v4();
    let named = Some(Named {
        key: "folder_trust",
        attempt_id: Some(attempt),
    });
    assert_eq!(answer(named, false).layer, "off");
    let on = answer(named, true);
    assert_eq!(on.layer, "on");
    assert_eq!(on.dialog.as_deref(), Some("folder_trust"));
    assert_eq!(on.attempt_id, Some(attempt));
}

#[test]
fn context_of_a_request_with_a_session_carries_it() {
    let request = BlockedDialogRequest {
        screen: "x".to_owned(),
        session: Some("abc".to_owned()),
    };
    assert_eq!(context_of(&request), json!({"session": "abc"}));
}

#[tokio::test]
async fn post_blocked_dialog_with_the_layer_off_answers_off_and_no_dialog() -> anyhow::Result<()> {
    let config = parse(&["mike", "--persist-enabled", "0"])?;
    let state = AppState::new(config).await?;
    let request = BlockedDialogRequest {
        screen: "Do you trust the files in this folder?".to_owned(),
        session: None,
    };
    let Json(reply) = post_blocked_dialog(State(state), Json(request)).await;
    assert_eq!(reply.layer, "off");
    assert_eq!(reply.dialog, None);
    Ok(())
}

#[tokio::test]
async fn post_blocked_dialog_shown_refuses_what_is_no_digest_and_says_when_it_cannot_store()
-> anyhow::Result<()> {
    let config = parse(&["mike", "--persist-enabled", "0"])?;
    let state = AppState::new(config).await?;
    let attempt = uuid::Uuid::new_v4();
    let post = async |shown| {
        post_blocked_dialog_shown(State(state.clone()), Json(shown))
            .await
            .map_err(|(status, _)| status)
            .map(|_| ())
    };
    let malformed = Shown {
        attempt_id: attempt,
        status_digest: "blocked by the login dialog".to_owned(),
    };
    assert_eq!(post(malformed).await, Err(StatusCode::BAD_REQUEST));
    let good = Shown::of(attempt, "blocked by the login dialog");
    assert_eq!(post(good).await, Err(StatusCode::SERVICE_UNAVAILABLE));
    Ok(())
}
