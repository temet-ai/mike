use super::{Refusal, append};
use crate::reminders::appender::{AppendRefusal, append_block_to_last_user_message};
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::wire::splice::assert_changed_only_within;

const CLAUDE_CODE_BODY: &str = r#"{"model":"claude-opus-4","messages":[{"role":"user","content":[{"type":"text","text":"q"}]},{"role":"assistant","content":[{"type":"thinking","thinking":"t","signature":"sig"},{"type":"text","text":"a"}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"},{"type":"text","text":"next","cache_control":{"type":"ephemeral"}}]}],"system":[{"type":"text","text":"sys","cache_control":{"type":"ephemeral"}}],"tools":[],"thinking":{"type":"enabled","budget_tokens":1024},"stream":true}"#;

fn reminder(payload: &str) -> SystemReminder {
    SystemReminder {
        source: ReminderSource::Diagnostic,
        payload: payload.to_string(),
    }
}

#[test]
fn appender_keeps_bytes_outside_span() -> anyhow::Result<()> {
    let out = append_block_to_last_user_message(CLAUDE_CODE_BODY.as_bytes(), "REMINDER")
        .map_err(|refusal| anyhow::anyhow!("{refusal:?}"))?;
    assert_changed_only_within(
        CLAUDE_CODE_BODY.as_bytes(),
        &out,
        &["/messages/2/content"],
    );
    Ok(())
}

#[test]
fn appender_span_is_after_the_last_assistant_message_so_never_before_thinking() -> anyhow::Result<()>
{
    let out = append_block_to_last_user_message(CLAUDE_CODE_BODY.as_bytes(), "REMINDER")
        .map_err(|refusal| anyhow::anyhow!("{refusal:?}"))?;
    let thinking = CLAUDE_CODE_BODY
        .find(r#""signature":"sig"}"#)
        .ok_or_else(|| anyhow::anyhow!("thinking block missing"))?;
    assert_eq!(out[..thinking], CLAUDE_CODE_BODY.as_bytes()[..thinking]);
    let ends_in_assistant =
        br#"{"messages":[{"role":"user","content":"q"},{"role":"assistant","content":[{"type":"thinking","thinking":"t","signature":"s"}]}]}"#;
    assert_eq!(
        append_block_to_last_user_message(ends_in_assistant, "REMINDER"),
        Err(AppendRefusal::NoUserTurn)
    );
    Ok(())
}

#[test]
fn appender_unspliceable_duplicate_messages_key_is_refused() {
    let raw = br#"{"messages":[],"messages":[{"role":"user","content":[{"type":"text","text":"q"}]}]}"#;
    assert_eq!(
        append_block_to_last_user_message(raw, "REMINDER"),
        Err(AppendRefusal::Unspliceable)
    );
    let session = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        append(&session, &reminder("REMINDER"), raw, RequestId::next()),
        Err(Refusal::Unspliceable)
    );
}
