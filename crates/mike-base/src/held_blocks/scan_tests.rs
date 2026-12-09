use super::*;

fn body(value: serde_json::Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

const IDENTITY: &str = "<system-reminder source=\"proxy-self-identity\">\nThis Claude Code session's session_id is: abc\n</system-reminder>";
const IDENTITY_ESCAPED: &str = "&lt;system-reminder source=\"proxy-self-identity\">\nThis Claude Code session's session_id is: abc\n&lt;/system-reminder>";

#[test]
fn blocks_in_raw_and_escaped_forms_hash_the_same() {
    let raw = blocks_in(IDENTITY);
    let escaped = blocks_in(IDENTITY_ESCAPED);
    assert_eq!(raw.len(), 1);
    assert_eq!(raw, escaped);
    assert_eq!(raw[0].source, "proxy-self-identity");
}

#[test]
fn blocks_in_a_block_without_a_source_is_left_out() {
    assert!(blocks_in("<system-reminder>\nplain\n</system-reminder>").is_empty());
}

#[test]
fn blocks_in_two_blocks_in_one_text_are_both_found() {
    let text = format!(
        "{IDENTITY}\n<system-reminder source=\"proxy-workspace-briefing\">\nroster\n</system-reminder>"
    );
    let sources: Vec<String> = blocks_in(&text).into_iter().map(|k| k.source).collect();
    assert_eq!(sources, ["proxy-self-identity", "proxy-workspace-briefing"]);
}

#[test]
fn scan_continue_body_puts_every_block_in_the_tail() -> anyhow::Result<()> {
    let raw = body(serde_json::json!({
        "thread": {"type": "continue", "previous_message_id": "m1"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": IDENTITY}]}]
    }));
    let Some((thread, scanned)) = scan(&raw) else {
        anyhow::bail!("body did not parse");
    };
    assert_eq!(thread, Thread::Continue);
    assert!(scanned.history.is_empty());
    assert_eq!(scanned.tail.len(), 1);
    Ok(())
}

#[test]
fn scan_create_body_splits_history_from_the_tail_at_the_last_assistant_message()
-> anyhow::Result<()> {
    let raw = body(serde_json::json!({
        "thread": {"type": "create"},
        "messages": [
            {"role": "user", "content": IDENTITY},
            {"role": "assistant", "content": [{"type": "text", "text": IDENTITY}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": IDENTITY}]},
                {"type": "text", "text": IDENTITY_ESCAPED}
            ]}
        ]
    }));
    let Some((thread, scanned)) = scan(&raw) else {
        anyhow::bail!("body did not parse");
    };
    assert_eq!(thread, Thread::Create);
    assert_eq!(
        scanned.history.len(),
        1,
        "the assistant's quote is not a delivery"
    );
    assert_eq!(
        scanned.tail.len(),
        1,
        "a tool result quoting a block is not a delivery"
    );
    Ok(())
}

#[test]
fn scan_body_without_thread_is_whole() -> anyhow::Result<()> {
    let raw = body(serde_json::json!({
        "messages": [{"role": "user", "content": "hi"}]
    }));
    let Some((thread, scanned)) = scan(&raw) else {
        anyhow::bail!("body did not parse");
    };
    assert_eq!(thread, Thread::Whole);
    assert!(scanned.tail.is_empty());
    Ok(())
}

#[test]
fn scan_not_json_is_none() {
    assert!(scan(b"not json").is_none());
}

#[test]
fn scan_create_opening_with_the_compaction_summary_is_compacted() -> anyhow::Result<()> {
    let raw = body(serde_json::json!({
        "thread": {"type": "create"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": "This session is being continued from a previous conversation that ran out of context."}]}]
    }));
    let Some((_, scanned)) = scan(&raw) else {
        anyhow::bail!("body did not parse");
    };
    assert!(scanned.compacted);
    Ok(())
}

#[test]
fn scan_create_quoting_the_summary_late_in_a_message_is_not_compacted() -> anyhow::Result<()> {
    let late = format!(
        "{} This session is being continued from a previous conversation",
        "x".repeat(300)
    );
    let raw = body(serde_json::json!({
        "thread": {"type": "create"},
        "messages": [{"role": "user", "content": late}]
    }));
    let Some((_, scanned)) = scan(&raw) else {
        anyhow::bail!("body did not parse");
    };
    assert!(!scanned.compacted);
    Ok(())
}

#[test]
fn scan_summary_hash_same_for_resend_and_differs_for_new_summary() -> anyhow::Result<()> {
    let summary_body = |text: &str, thread: Option<&str>| {
        let mut value = serde_json::json!({
            "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
        });
        if let Some(kind) = thread {
            value["thread"] = serde_json::json!({"type": kind});
        }
        body(value)
    };
    let first = "This session is being continued from a previous conversation. Summary one.";
    let second = "This session is being continued from a previous conversation. Summary two.";
    let hash = |raw: Vec<u8>| scan(&raw).and_then(|(_, scanned)| scanned.summary);
    let created = hash(summary_body(first, Some("create")));
    anyhow::ensure!(
        created.is_some(),
        "a create body opening with a summary has a hash"
    );
    assert_eq!(created, hash(summary_body(first, None)));
    assert_ne!(created, hash(summary_body(second, Some("create"))));
    assert_eq!(hash(summary_body(first, Some("continue"))), None);
    Ok(())
}
