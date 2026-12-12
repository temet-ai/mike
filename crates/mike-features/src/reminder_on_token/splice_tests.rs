use super::stage::declined_reason;
use super::{DEFAULT_TIMEOUT, Outcome, apply_with_resolver};
use crate::conversation::{ContinuedReply, NO_REPLY};
use crate::wire::splice::assert_changed_only_within;

const B64: &str = "eyJ2IjogMSwgImludGVudCI6ICJyMiIsICJwYXR0ZXJuIjogIkZvb0JhciIsICJwYXRocyI6IFtdLCAiZmxhZ3MiOiBbXX0=";

fn hook_text() -> anyhow::Result<String> {
    Ok(serde_json::to_string(&format!(
        "<system-reminder>\nPostToolUse:Bash hook additional context: \u{E000}{B64}\u{E001}\n</system-reminder>"
    ))?)
}

fn claude_code_body(assistant_blocks: &str, extra_root: &str) -> anyhow::Result<String> {
    let hook = hook_text()?;
    Ok(format!(
        r#"{{"model":"claude-opus-4",{extra_root}"messages":[{{"role":"user","content":[{{"type":"text","text":"go"}}]}},{{"role":"assistant","content":[{assistant_blocks}]}},{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"id1","content":"grep output"}},{{"type":"text","text":{hook},"cache_control":{{"type":"ephemeral","ttl":"1h"}}}}]}}],"system":[{{"type":"text","text":"sys"}}],"tools":[],"stream":true}}"#
    ))
}

const PLAIN_ASSISTANT: &str = r#"{"type":"text","text":"ok"}"#;

#[tokio::test]
async fn reminder_on_token_keeps_bytes_outside_span() -> anyhow::Result<()> {
    let body = claude_code_body(PLAIN_ASSISTANT, "")?;
    let out = apply_with_resolver(body.as_bytes(), true, &NO_REPLY, DEFAULT_TIMEOUT, |_| {
        Some("ANSWER".to_string())
    })
    .await;
    let Outcome::Resolved { new_body } = out else {
        anyhow::bail!("expected Resolved, got {out:?}");
    };
    assert_changed_only_within(body.as_bytes(), &new_body, &["/messages/2/content/1/text"]);

    let stripped =
        apply_with_resolver(body.as_bytes(), false, &NO_REPLY, DEFAULT_TIMEOUT, |_| None).await;
    let Outcome::Stripped { new_body } = stripped else {
        anyhow::bail!("expected Stripped, got {stripped:?}");
    };
    assert_changed_only_within(body.as_bytes(), &new_body, &["/messages/2/content"]);
    Ok(())
}

#[tokio::test]
async fn reminder_on_token_before_thinking_in_an_earlier_message_still_splices()
-> anyhow::Result<()> {
    let thinking =
        r#"{"type":"thinking","thinking":"t","signature":"s"},{"type":"text","text":"ok"}"#;
    let body = claude_code_body(thinking, "")?;
    let out =
        apply_with_resolver(body.as_bytes(), false, &NO_REPLY, DEFAULT_TIMEOUT, |_| None).await;
    assert!(matches!(out, Outcome::Stripped { .. }), "{out:?}");
    Ok(())
}

#[tokio::test]
async fn reminder_on_token_continued_reply_with_thinking_is_before_thinking() -> anyhow::Result<()>
{
    let body = claude_code_body(PLAIN_ASSISTANT, "")?;
    let reply = ContinuedReply::from_value(&serde_json::json!({
        "role": "assistant",
        "content": [{"type": "thinking", "thinking": "t", "signature": "s"}],
    }));
    let out = apply_with_resolver(body.as_bytes(), true, &reply, DEFAULT_TIMEOUT, |_| {
        panic!("the resolver must not run when the edit lands before thinking")
    })
    .await;
    assert_eq!(out, Outcome::BeforeThinking);
    assert_eq!(declined_reason(&out), "reminder_on_token_before_thinking");
    Ok(())
}

#[tokio::test]
async fn reminder_on_token_unspliceable_body_is_left_unchanged() -> anyhow::Result<()> {
    let body = claude_code_body(PLAIN_ASSISTANT, r#""model":"claude-opus-4","#)?;
    let out =
        apply_with_resolver(body.as_bytes(), false, &NO_REPLY, DEFAULT_TIMEOUT, |_| None).await;
    assert_eq!(out, Outcome::Unspliceable);
    assert_eq!(declined_reason(&out), "reminder_on_token_unspliceable");
    Ok(())
}
