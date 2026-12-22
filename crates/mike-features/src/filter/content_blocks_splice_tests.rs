use super::content_blocks::transform_body;
use super::content_blocks_test_support::{body_bytes, cfg, rule, rule_with_id};
use super::{FilterAction, FilterKind, FilterOutcome};
use serde_json::{Value, json};

fn top_level_spans(body: &[u8]) -> anyhow::Result<std::collections::HashMap<String, String>> {
    let fields: std::collections::HashMap<&str, &serde_json::value::RawValue> =
        serde_json::from_slice(body)?;
    Ok(fields
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.get().to_string()))
        .collect())
}

#[test]
fn rewrite_leaves_untouched_top_level_fields_byte_identical() -> anyhow::Result<()> {
    let raw: &[u8] = br#"{"model":"m","system":[{"type":"text","text":"preamble. anchor phrase here. more text follows."}],"tools":[{"name":"Bash","description":"runs a shell command","input_schema":{"type":"object"}}],"messages":[{"role":"user","content":"hi"}]}"#;
    let c = cfg(vec![rule(
        "append",
        FilterKind::TextSubstring,
        "anchor phrase here",
        FilterAction::Append,
        Some(" EXTRA"),
    )]);

    let FilterOutcome::Rewrote { new_body, .. } = transform_body(raw, &c, None) else {
        anyhow::bail!("expected Rewrote — the anchor is present and the rule is enabled");
    };

    let before = top_level_spans(raw)?;
    let after = top_level_spans(&new_body)?;
    for (key, before_bytes) in &before {
        if key == "system" {
            continue;
        }
        let after_bytes = after
            .get(key)
            .ok_or_else(|| anyhow::anyhow!("key `{key}` missing from the rewritten body"))?;
        assert_eq!(
            before_bytes, after_bytes,
            "key `{key}` must stay byte-identical when only `system` changed \
             (a whole-body reserialize would resort `tools[0]`'s keys and make \
             this fail — see issue #166)"
        );
    }

    let v: Value = serde_json::from_slice(&new_body)?;
    assert_eq!(
        v["system"][0]["text"],
        "preamble. anchor phrase here EXTRA. more text follows."
    );
    Ok(())
}

#[test]
fn sent_content_captures_a_system_only_rewrite_alongside_a_tools_array() -> anyhow::Result<()> {
    let raw: &[u8] = br#"{"model":"m","system":[{"type":"text","text":"preamble. anchor phrase here. more text follows."}],"tools":[{"name":"Bash","description":"runs a shell command","input_schema":{"type":"object"}}],"messages":[{"role":"user","content":"hi"}]}"#;
    let c = cfg(vec![rule(
        "append",
        FilterKind::TextSubstring,
        "anchor phrase here",
        FilterAction::Append,
        Some(" EXTRA"),
    )]);

    let FilterOutcome::Rewrote { new_body, .. } = transform_body(raw, &c, None) else {
        anyhow::bail!("expected Rewrote — the anchor is present and the rule is enabled");
    };

    let rebuilt =
        crate::store::persistence::sent_content::sent_round_trip_in_memory(raw, &new_body)
            .map_err(|e| anyhow::anyhow!("the sent body did not rebuild: {e}"))?;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&rebuilt)?,
        serde_json::from_slice::<serde_json::Value>(&new_body)?,
        "the stored sent content must rebuild what the filter forwarded upstream"
    );
    Ok(())
}

#[test]
fn issue_166_rule_71_anchor_in_the_identity_block_never_fires() -> anyhow::Result<()> {
    let body = body_bytes(json!({
        "model": "claude-opus-5",
        "system": [
            {"type": "text", "text": "cch=aaa cc_prev_req=bbb"},
            {"type": "text", "text": "You are Claude Code, Anthropic's official CLI for Claude."},
            {
                "type": "text",
                "text": "main prompt body",
                "cache_control": {"type": "ephemeral", "scope": "global", "ttl": "1h"},
            },
            {
                "type": "text",
                "text": "project guidance in the mutable tail",
                "cache_control": {"type": "ephemeral", "ttl": "1h"},
            },
        ],
        "messages": [{"role": "user", "content": "hi"}],
    }))?;
    let c = cfg(vec![rule_with_id(
        71,
        FilterKind::TextSubstring,
        "You are Claude Code, Anthropic's official CLI for Claude.",
        FilterAction::Append,
        Some("\n\n# Communicating with the user\n..."),
    )]);

    match transform_body(&body, &c, None) {
        FilterOutcome::Unchanged => Ok(()),
        FilterOutcome::Rewrote {
            firing_rule_ids, ..
        }
        | FilterOutcome::Unspliceable { firing_rule_ids } => Err(anyhow::anyhow!(
            "expected Unchanged — the anchor sits in system[1], before the last \
             globally-scoped block at system[2], so the rule must never reach \
             apply_rules_to_text; got a rewrite with firing_rule_ids={firing_rule_ids:?}"
        )),
    }
}

#[test]
fn rewrite_keeps_unmatched_system_blocks_byte_identical_with_their_key_order() -> anyhow::Result<()>
{
    let first = r#"{"type":"text","text":"You are Claude Code."}"#;
    let raw = format!(
        r#"{{"model":"m","system":[{first},{{"type":"text","text":"keep. anchor phrase here. end."}}],"messages":[{{"role":"user","content":"hi"}}]}}"#
    );
    let c = cfg(vec![rule(
        "append",
        FilterKind::TextSubstring,
        "anchor phrase here",
        FilterAction::Append,
        Some(" EXTRA"),
    )]);

    let FilterOutcome::Rewrote { new_body, .. } = transform_body(raw.as_bytes(), &c, None) else {
        anyhow::bail!("expected Rewrote — the anchor is in system[1]");
    };

    let after = std::str::from_utf8(&new_body)?;
    assert!(
        after.contains(&format!(r#""system":[{first},"#)),
        "system[0] matched no rule, so its bytes and key order must survive the rewrite: {after}"
    );
    let rewritten: Value = serde_json::from_slice(&new_body)?;
    assert!(
        rewritten["system"][1]["text"]
            .as_str()
            .is_some_and(|t| t.contains("EXTRA"))
    );
    Ok(())
}

#[test]
fn appended_items_leave_the_earlier_items_byte_identical() -> anyhow::Result<()> {
    let raw =
        br#"{"system":[{"type":"text","text":"a"},{"type":"text","text":"b"}],"messages":[]}"#;
    let value = json!({
        "system": [
            {"type": "text", "text": "a"},
            {"type": "text", "text": "B"},
            {"type": "text", "text": "c"},
        ],
        "messages": [],
    });
    let out = crate::wire::splice::splice_edit(raw, &value)
        .map_err(|e| anyhow::anyhow!("the system array must splice: {e:?}"))?
        .bytes;
    let text = std::str::from_utf8(&out)?;
    assert!(
        text.starts_with(r#"{"system":[{"type":"text","text":"a"},"#),
        "an unchanged item keeps its bytes and key order: {text}"
    );
    let back: Value = serde_json::from_slice(&out)?;
    assert_eq!(back, value);
    Ok(())
}

#[test]
fn filter_keeps_bytes_outside_span() -> anyhow::Result<()> {
    let raw: &[u8] = br#"{"model":"claude-opus-4","messages":[{"role":"user","content":[{"type":"text","text":"<noise>x</noise>"},{"type":"text","text":"keep","cache_control":{"type":"ephemeral"}}]}],"system":[{"type":"text","text":"You are Claude Code.","cache_control":{"type":"ephemeral","scope":"global"}},{"type":"text","text":"preamble. anchor phrase here. more."}],"tools":[{"name":"Bash","input_schema":{"type":"object"}}],"metadata":{"user_id":"u"},"stream":true}"#;
    let c = cfg(vec![
        rule(
            "append",
            FilterKind::TextSubstring,
            "anchor phrase here",
            FilterAction::Append,
            Some(" EXTRA"),
        ),
        rule(
            "drop",
            FilterKind::XmlTag,
            "noise",
            FilterAction::Drop,
            None,
        ),
    ]);
    let FilterOutcome::Rewrote { new_body, .. } = transform_body(raw, &c, None) else {
        anyhow::bail!("expected Rewrote");
    };
    crate::wire::splice::assert_changed_only_within(
        raw,
        &new_body,
        &["/messages/0/content", "/system/1/text"],
    );
    let text = std::str::from_utf8(&new_body)?;
    assert!(text.contains(
        r#""content":[{"type":"text","text":"keep","cache_control":{"type":"ephemeral"}}]"#
    ));
    Ok(())
}

#[test]
fn filter_unspliceable_body_is_refused_with_the_firing_rules() -> anyhow::Result<()> {
    let raw: &[u8] =
        br#"{"model":"m","model":"m","system":[{"type":"text","text":"anchor phrase here"}]}"#;
    let c = cfg(vec![rule_with_id(
        5,
        FilterKind::TextSubstring,
        "anchor phrase here",
        FilterAction::Append,
        Some(" EXTRA"),
    )]);
    let FilterOutcome::Unspliceable { firing_rule_ids } = transform_body(raw, &c, None) else {
        anyhow::bail!("a body the splice cannot place must not be rewritten");
    };
    assert_eq!(firing_rule_ids, vec![5]);
    Ok(())
}

fn trim_and_drop_rules() -> super::FilterConfig {
    cfg(vec![
        rule(
            "trim",
            FilterKind::TextSubstring,
            " cut here",
            FilterAction::Drop,
            None,
        ),
        rule(
            "drop",
            FilterKind::XmlTag,
            "noise",
            FilterAction::Drop,
            None,
        ),
    ])
}

#[test]
fn filter_dropping_a_block_keeps_the_bytes_of_an_edited_neighbour() -> anyhow::Result<()> {
    let raw: &[u8] = br#"{"model":"m","messages":[{"role":"user","content":[{"type":"text","text":"<noise>x</noise>"},{"type":"text","text":"keep cut here","cache_control":{"type":"ephemeral","ttl":"1h"}}]}],"stream":true}"#;
    let FilterOutcome::Rewrote { new_body, .. } = transform_body(raw, &trim_and_drop_rules(), None)
    else {
        anyhow::bail!("expected Rewrote");
    };
    assert_eq!(
        std::str::from_utf8(&new_body)?,
        r#"{"model":"m","messages":[{"role":"user","content":[{"type":"text","text":"keep","cache_control":{"type":"ephemeral","ttl":"1h"}}]}],"stream":true}"#
    );
    Ok(())
}

#[test]
fn filter_rewrites_a_long_conversation_in_place() -> anyhow::Result<()> {
    let messages = (0..200)
        .map(|i| {
            let text = if i % 199 == 0 {
                "keep cut here"
            } else {
                "same"
            };
            format!(r#"{{"role":"user","content":[{{"type":"text","text":"{text}"}}]}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    let raw = format!(
        r#"{{"model":"m","messages":[{messages}],"system":[{{"type":"text","text":"prompt cut here"}}],"stream":true}}"#
    );
    let FilterOutcome::Rewrote { new_body, .. } =
        transform_body(raw.as_bytes(), &trim_and_drop_rules(), None)
    else {
        anyhow::bail!("a long conversation must still be filtered");
    };
    crate::wire::splice::assert_changed_only_within(
        raw.as_bytes(),
        &new_body,
        &[
            "/messages/0/content/0/text",
            "/messages/199/content/0/text",
            "/system/0/text",
        ],
    );
    Ok(())
}
