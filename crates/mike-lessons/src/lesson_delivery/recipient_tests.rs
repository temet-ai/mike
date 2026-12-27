use mike_base::extract::request::TurnOrigin;
use uuid::Uuid;

use super::*;

#[test]
fn exact_name_keeps_its_version_and_drops_the_context_marker() {
    for (name, expected) in [
        ("claude-opus-5-6", "claude-opus-5-6"),
        (" Claude-Opus-5-6[1m] ", "claude-opus-5-6"),
        ("claude-haiku-4-5-20251001", "claude-haiku-4-5-20251001"),
        ("anthropic/claude-opus-4.8", "anthropic/claude-opus-4.8"),
        ("gpt-5.1-codex", "gpt-5.1-codex"),
    ] {
        assert_eq!(exact(name).as_deref(), Some(expected), "{name}");
    }
}

#[test]
fn exact_name_of_an_alias_or_a_malformed_name_is_unknown() {
    let too_long = "claude-5".repeat(LONGEST_NAME);
    for name in [
        "",
        "opus",
        "sonnet[1m]",
        "opusplan",
        "default",
        "claude-3-5-sonnet-latest",
        "arn:aws:bedrock:eu-west-1:1:application-inference-profile/a",
        "<synthetic>",
        "claude opus 5",
        "claude-opus-5-6[1m",
        too_long.as_str(),
    ] {
        assert_eq!(exact(name), None, "{name}");
    }
}

#[tokio::test]
async fn model_of_an_alias_does_not_fall_back_to_the_previous_model() {
    let session = Uuid::new_v4().to_string();
    let main = (&TurnOrigin::Primary, false);
    client_model::seen(&session, main, Some("claude-opus-5-6"));
    assert_eq!(model(&session), None, "no request is being served");
    for (told, expected) in [
        (Some("claude-sonnet-5-6[1m]"), Some("claude-sonnet-5-6")),
        (Some("opus"), None),
        (None, None),
    ] {
        let found = client_model::within(&session, told, async { model(&session) }).await;
        assert_eq!(found.as_deref(), expected, "{told:?}");
    }
}

#[test]
fn client_model_is_the_told_one_and_the_last_one_only_after_a_tool() {
    let session = Uuid::new_v4().to_string();
    let last = Some("claude-opus-5-6");
    let told = Some("claude-sonnet-5-6");
    assert_eq!(of_client(&session, None, true), None);
    client_model::seen(&session, (&TurnOrigin::Primary, false), last);
    for (told, after_a_tool, expected) in [
        (told, false, told),
        (told, true, told),
        (Some("opus"), true, Some("opus")),
        (None, true, last),
        (None, false, None),
    ] {
        let found = of_client(&session, told, after_a_tool);
        assert_eq!(found.as_deref(), expected, "{told:?} {after_a_tool}");
    }
}
