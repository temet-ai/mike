use serde_json::{Value, json};

use super::*;
use crate::conversation::ContinuedReply;

const CLAUDE_CODE_BODY: &str = r#"{"model":"claude-opus-4","messages":[{"role":"user","content":[{"type":"text","text":"hello"},{"type":"text","text":"second","cache_control":{"type":"ephemeral"}}]},{"role":"assistant","content":[{"type":"text","text":"hi"}]},{"role":"user","content":"plain"}],"system":[{"type":"text","text":"You are Claude Code.","cache_control":{"type":"ephemeral","scope":"global"}},{"type":"text","text":"project rules"}],"tools":[{"name":"Read","description":"read","input_schema":{"type":"object"}}],"thinking":{"type":"enabled","budget_tokens":1000},"stream":true}"#;

fn edited(edit: impl FnOnce(&mut Value)) -> anyhow::Result<(Vec<u8>, Value)> {
    let mut value: Value = serde_json::from_str(CLAUDE_CODE_BODY)?;
    edit(&mut value);
    let spliced = splice_edit(CLAUDE_CODE_BODY.as_bytes(), &value)
        .map_err(|e| anyhow::anyhow!("unspliceable: {e:?}"))?;
    Ok((spliced.bytes, value))
}

fn parses_to(bytes: &[u8], value: &Value) -> anyhow::Result<()> {
    let parsed: Value = serde_json::from_slice(bytes)?;
    assert_eq!(&parsed, value);
    Ok(())
}

#[test]
fn splice_unchanged_value_emits_no_splices() -> anyhow::Result<()> {
    let value: Value = serde_json::from_str(CLAUDE_CODE_BODY)?;
    let splices =
        diff_splices(CLAUDE_CODE_BODY.as_bytes(), &value).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    assert!(splices.is_empty(), "{splices:?}");
    Ok(())
}

#[test]
fn splice_leaf_change_replaces_only_that_string() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| v["system"][1]["text"] = json!("rules, trimmed"))?;
    parses_to(&bytes, &value)?;
    let splices =
        diff_splices(CLAUDE_CODE_BODY.as_bytes(), &value).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    assert_eq!(splices.len(), 1);
    assert_eq!(splices[0].pointer, "/system/1/text");
    assert_eq!(splices[0].bytes, br#""rules, trimmed""#);
    assert_changed_only_within(CLAUDE_CODE_BODY.as_bytes(), &bytes, &["/system/1/text"]);
    Ok(())
}

#[test]
fn splice_member_added_keeps_existing_key_order() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| v["messages"][1]["id"] = json!("x"))?;
    parses_to(&bytes, &value)?;
    let text = String::from_utf8(bytes.clone())?;
    assert!(
        text.contains(r#"{"role":"assistant","content":[{"type":"text","text":"hi"}],"id":"x"}"#)
    );
    assert_changed_only_within(CLAUDE_CODE_BODY.as_bytes(), &bytes, &["/messages/1"]);
    Ok(())
}

#[test]
fn splice_member_removed_takes_its_comma() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| {
        if let Some(block) = v["messages"][0]["content"][1].as_object_mut() {
            block.remove("cache_control");
        }
    })?;
    parses_to(&bytes, &value)?;
    let text = String::from_utf8(bytes.clone())?;
    assert!(text.contains(r#"{"type":"text","text":"second"}"#));
    assert_changed_only_within(
        CLAUDE_CODE_BODY.as_bytes(),
        &bytes,
        &["/messages/0/content/1"],
    );
    Ok(())
}

#[test]
fn splice_first_member_removed_keeps_the_rest() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| {
        if let Some(root) = v.as_object_mut() {
            root.remove("model");
        }
    })?;
    parses_to(&bytes, &value)?;
    assert!(bytes.starts_with(br#"{"messages":[{"role":"user""#));
    Ok(())
}

#[test]
fn splice_array_item_dropped_leaves_neighbours_untouched() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| {
        if let Some(system) = v["system"].as_array_mut() {
            system.remove(1);
        }
    })?;
    parses_to(&bytes, &value)?;
    let splices =
        diff_splices(CLAUDE_CODE_BODY.as_bytes(), &value).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    assert_eq!(splices.len(), 1);
    assert_eq!(splices[0].pointer, "/system");
    assert_changed_only_within(CLAUDE_CODE_BODY.as_bytes(), &bytes, &["/system"]);
    let text = String::from_utf8(bytes)?;
    assert!(text.contains(
        r#""system":[{"type":"text","text":"You are Claude Code.","cache_control":{"type":"ephemeral","scope":"global"}}],"tools""#
    ));
    Ok(())
}

#[test]
fn splice_array_item_dropped_and_another_changed() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| {
        if let Some(content) = v["messages"][0]["content"].as_array_mut() {
            content.remove(0);
            content[0]["text"] = json!("second, edited");
        }
    })?;
    parses_to(&bytes, &value)?;
    let text = String::from_utf8(bytes)?;
    assert!(text.contains(
        r#"[{"type":"text","text":"second, edited","cache_control":{"type":"ephemeral"}}]"#
    ));
    Ok(())
}

#[test]
fn splice_array_item_appended_and_inserted() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| {
        if let Some(content) = v["messages"][0]["content"].as_array_mut() {
            content.insert(0, json!({"type": "text", "text": "front"}));
            content.push(json!({"type": "text", "text": "back"}));
        }
    })?;
    parses_to(&bytes, &value)?;
    assert_changed_only_within(
        CLAUDE_CODE_BODY.as_bytes(),
        &bytes,
        &["/messages/0/content"],
    );
    Ok(())
}

#[test]
fn splice_every_item_removed_then_one_added() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| v["tools"] = json!([{"name": "Bash"}]))?;
    parses_to(&bytes, &value)?;
    let (bytes, value) = edited(|v| v["tools"] = json!([]))?;
    parses_to(&bytes, &value)?;
    assert!(String::from_utf8(bytes)?.contains(r#""tools":[],"#));
    Ok(())
}

#[test]
fn splice_string_content_becomes_block_array() -> anyhow::Result<()> {
    let (bytes, value) = edited(|v| {
        v["messages"][2]["content"] =
            json!([{"type": "text", "text": "plain"}, {"type": "text", "text": "added"}]);
    })?;
    parses_to(&bytes, &value)?;
    assert_changed_only_within(
        CLAUDE_CODE_BODY.as_bytes(),
        &bytes,
        &["/messages/2/content"],
    );
    Ok(())
}

#[test]
fn splice_keeps_whitespace_and_escapes_outside_the_edit() -> anyhow::Result<()> {
    let raw = "{ \"a\" : [ 1 , \"x\\\"y\" , 3 ] ,\n \"b\\/c\" : { \"d\" : null } }";
    let mut value: Value = serde_json::from_str(raw)?;
    value["a"][2] = json!(4);
    let spliced = splice_edit(raw.as_bytes(), &value).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    assert_eq!(
        String::from_utf8(spliced.bytes)?,
        "{ \"a\" : [ 1 , \"x\\\"y\" , 4 ] ,\n \"b\\/c\" : { \"d\" : null } }"
    );
    Ok(())
}

#[test]
fn splice_duplicate_key_is_unspliceable() -> anyhow::Result<()> {
    let raw = br#"{"messages":[1],"messages":[2]}"#;
    let value = json!({"messages": [3]});
    assert_eq!(diff_splices(raw, &value), Err(Unspliceable::DuplicateKey));
    Ok(())
}

#[test]
fn splice_duplicate_keys_cannot_hide_an_added_member() {
    let raw = br#"{"messages":[{"type":"text","type":"text"}]}"#;
    let value = json!({"messages": [{"type": "text", "text": "added"}]});
    assert_eq!(diff_splices(raw, &value), Err(Unspliceable::DuplicateKey));
}

#[test]
fn splice_not_json_is_unspliceable() {
    assert_eq!(
        diff_splices(b"{\"a\":", &json!({})),
        Err(Unspliceable::NotJson)
    );
}

#[test]
fn splice_overlapping_splices_refused() {
    let splice = |start, end| Splice {
        range: crate::wire::manifest::ByteRange { start, end },
        pointer: String::new(),
        bytes: Vec::new(),
    };
    assert!(apply_splices(b"0123456789", &[splice(2, 6), splice(4, 8)]).is_none());
}

#[test]
fn splice_fence_marks_system_tools_and_earlier_messages() -> anyhow::Result<()> {
    let body = json!({"messages": [
        {"role": "user", "content": "q"},
        {"role": "assistant", "content": [{"type": "thinking", "thinking": "t", "signature": "s"}, {"type": "text", "text": "a"}]},
        {"role": "user", "content": "next"},
    ]});
    let fence = ThinkingFence::of(&body, &ContinuedReply::none());
    assert!(fence.is_before("/system/1/text"));
    assert!(fence.is_before("/tools"));
    assert!(fence.is_before("/messages/0/content"));
    assert!(fence.is_before("/messages/1/content/1/text"));
    assert!(fence.is_before("/messages"));
    assert!(!fence.is_before("/messages/2/content"));
    assert!(!fence.is_before("/metadata"));
    Ok(())
}

#[test]
fn splice_fence_without_thinking_marks_nothing() {
    let body = json!({"messages": [{"role": "user", "content": "q"}]});
    let fence = ThinkingFence::of(&body, &ContinuedReply::none());
    assert!(!fence.is_before("/system/0/text"));
}

#[test]
fn splice_fence_continued_reply_with_thinking_marks_everything() {
    let body = json!({"messages": [{"role": "user", "content": "q"}]});
    let reply = ContinuedReply::from_value(&json!({
        "role": "assistant",
        "content": [{"type": "thinking", "thinking": "t", "signature": "s"}],
    }));
    let fence = ThinkingFence::of(&body, &reply);
    assert!(fence.is_before("/messages/0/content"));
}

#[test]
fn splice_locate_pointer_finds_nested_span() -> anyhow::Result<()> {
    let span = locate_pointer(CLAUDE_CODE_BODY.as_bytes(), "/system/1/text")
        .ok_or_else(|| anyhow::anyhow!("not found"))?;
    assert_eq!(
        &CLAUDE_CODE_BODY[span.start..span.end],
        r#""project rules""#
    );
    Ok(())
}

#[test]
#[should_panic(expected = "bytes")]
fn splice_assert_catches_a_change_outside_the_span() {
    let after = CLAUDE_CODE_BODY.replace(r#""stream":true"#, r#""stream":false"#);
    assert_changed_only_within(CLAUDE_CODE_BODY.as_bytes(), after.as_bytes(), &["/system"]);
}

#[test]
fn splice_large_changed_window_refuses_instead_of_rewriting_unchanged_siblings()
-> anyhow::Result<()> {
    let items = (0..70)
        .map(|i| format!(r#""keep\/{i}""#))
        .collect::<Vec<_>>()
        .join(",");
    let raw = format!(r#"{{"system":["drop",{items},"last"]}}"#);
    let mut value: Value = serde_json::from_str(&raw)?;
    let system = value["system"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("system must be an array"))?;
    system.remove(0);
    let last = system
        .last_mut()
        .ok_or_else(|| anyhow::anyhow!("last item missing"))?;
    *last = json!("changed");
    assert_eq!(
        splice_edit(raw.as_bytes(), &value),
        Err(Unspliceable::AlignmentLimit)
    );
    Ok(())
}

fn splice_text(raw: &str, edit: impl FnOnce(&mut Value)) -> anyhow::Result<String> {
    let mut value: Value = serde_json::from_str(raw)?;
    edit(&mut value);
    let spliced = splice_edit(raw.as_bytes(), &value).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    parses_to(&spliced.bytes, &value)?;
    Ok(String::from_utf8(spliced.bytes)?)
}

fn items(value: &mut Value) -> &mut Vec<Value> {
    value
        .as_array_mut()
        .unwrap_or_else(|| panic!("fixture must be an array"))
}

const PLAIN_THEN_CACHED: &str = r#"[{"type":"text","text":"noise"},{"type":"text","text":"keep cut","cache_control":{"type":"ephemeral","ttl":"1h"}}]"#;

#[test]
fn splice_item_dropped_before_an_edited_one_keeps_the_edited_items_own_bytes() -> anyhow::Result<()>
{
    let out = splice_text(PLAIN_THEN_CACHED, |v| {
        items(v).remove(0);
        v[0]["text"] = json!("keep");
    })?;
    assert_eq!(
        out,
        r#"[{"type":"text","text":"keep","cache_control":{"type":"ephemeral","ttl":"1h"}}]"#
    );
    Ok(())
}

#[test]
fn splice_item_inserted_before_an_edited_one_keeps_the_edited_items_own_bytes() -> anyhow::Result<()>
{
    let out = splice_text(PLAIN_THEN_CACHED, |v| {
        items(v).insert(1, json!({"type": "text", "text": "added"}));
        v[2]["text"] = json!("keep");
    })?;
    assert_eq!(
        out,
        r#"[{"type":"text","text":"noise"},{"text":"added","type":"text"},{"type":"text","text":"keep","cache_control":{"type":"ephemeral","ttl":"1h"}}]"#
    );
    Ok(())
}

#[test]
fn splice_item_dropped_and_another_appended_keeps_the_edited_items_own_bytes() -> anyhow::Result<()>
{
    let out = splice_text(PLAIN_THEN_CACHED, |v| {
        items(v).remove(0);
        v[0]["text"] = json!("keep");
        items(v).push(json!({"type": "text", "text": "added"}));
    })?;
    assert_eq!(
        out,
        r#"[{"type":"text","text":"keep","cache_control":{"type":"ephemeral","ttl":"1h"}},{"text":"added","type":"text"}]"#
    );
    Ok(())
}

fn numbered_messages(count: usize) -> String {
    let messages = (0..count)
        .map(|i| format!(r#"{{"role":"user","content":[{{"type":"text","text":"m\/{i}"}}]}}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(r#"{{"messages":[{messages}]}}"#)
}

#[test]
fn splice_edits_at_both_ends_of_a_long_conversation_touch_nothing_between() -> anyhow::Result<()> {
    let raw = numbered_messages(300);
    let out = splice_text(&raw, |v| {
        v["messages"][0]["content"][0]["text"] = json!("first");
        v["messages"][299]["content"][0]["text"] = json!("last");
    })?;
    assert_changed_only_within(
        raw.as_bytes(),
        out.as_bytes(),
        &["/messages/0/content/0/text", "/messages/299/content/0/text"],
    );
    Ok(())
}

#[test]
fn splice_long_array_shifted_by_one_refuses_instead_of_rewriting_unchanged_siblings()
-> anyhow::Result<()> {
    let raw = numbered_messages(100);
    let mut value: Value = serde_json::from_str(&raw)?;
    let messages = items(&mut value["messages"]);
    messages.remove(0);
    messages.push(json!({"role": "user", "content": "added"}));
    assert_eq!(
        splice_edit(raw.as_bytes(), &value),
        Err(Unspliceable::AlignmentLimit)
    );
    Ok(())
}

#[test]
fn splice_keeps_unusual_spellings_beside_an_edit() -> anyhow::Result<()> {
    for spelling in [
        "1.0",
        "-0",
        "1E+2",
        "0.1000",
        "12345678901234567890123",
        r#""\u00e9\/\ud83d\ude00""#,
        r#""a\"b,]}""#,
        r#""\\""#,
        "[ ]",
        "{ \n}",
        "[]",
        "{}",
        r#"{"ttl":"1h","te\u0078t":1.50}"#,
        "[1 ,2.0, [ ] ]",
    ] {
        let raw = format!(r#"{{"b":{spelling},"\u0061":"old","0":[{spelling} , "x"]}}"#);
        let out = splice_text(&raw, |v| {
            v["a"] = json!("new");
            v["0"][1] = json!("y");
        })?;
        assert_eq!(
            out,
            format!(r#"{{"b":{spelling},"\u0061":"new","0":[{spelling} , "y"]}}"#)
        );
    }
    Ok(())
}

#[test]
fn splice_members_and_items_come_and_go_at_either_end() -> anyhow::Result<()> {
    let cases = [
        (
            r#"{"b":1, "a":2, "c":3}"#,
            json!({"a": 2, "c": 3}),
            r#"{"a":2, "c":3}"#,
        ),
        (
            r#"{"b":1, "a":2, "c":3}"#,
            json!({"a": 2, "b": 1}),
            r#"{"b":1, "a":2}"#,
        ),
        (r#"{"b":1, "a":2, "c":3}"#, json!({"a": 2}), r#"{"a":2}"#),
        (
            r#"{"b":1, "a":2}"#,
            json!({"d": 4, "b": 1}),
            r#"{"b":1,"d":4}"#,
        ),
        (r#"{"b":1, "a":2}"#, json!({"d": 4}), r#"{"d":4}"#),
        (r#"{ "b":1 }"#, json!({}), "{}"),
        ("{ }", json!({"a": 1, "b": 2}), r#"{"a":1,"b":2}"#),
        ("[1, 2, 3]", json!([2, 3]), "[2, 3]"),
        ("[1, 2, 3]", json!([1, 2]), "[1, 2]"),
        ("[1, 2]", json!([0, 1, 2, 3]), "[0,1, 2,3]"),
        ("[ 1 ]", json!([]), "[]"),
        ("[ ]", json!([1, 2]), "[1,2]"),
    ];
    for (raw, edited, expected) in cases {
        let out = splice_text(raw, |v| *v = edited.clone())?;
        assert_eq!(out, expected, "{raw} edited to {edited}");
    }
    Ok(())
}
