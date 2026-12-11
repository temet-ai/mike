use bytes::Bytes;
use serde_json::Value;

use super::block_walk::walk_blocks;
use super::matcher::block_matches;
use super::{FilterConfig, FilterOutcome, FilterRule, rule_applies};
use crate::wire::splice::splice_edit;

pub fn transform_body(raw: &[u8], cfg: &FilterConfig, project_id: Option<i64>) -> FilterOutcome {
    let active: Vec<&FilterRule> = cfg
        .rules
        .iter()
        .filter(|r| rule_applies(r, project_id))
        .collect();
    if active.is_empty() {
        return FilterOutcome::Unchanged;
    }

    let mut value: Value = match serde_json::from_slice(raw) {
        Ok(v) => v,
        Err(_) => return FilterOutcome::Unchanged,
    };

    let mut firing_rule_ids: Vec<i64> = Vec::new();

    let Some(obj) = value.as_object_mut() else {
        return FilterOutcome::Unchanged;
    };
    let system_changed = if let Some(Value::Array(arr)) = obj.get_mut("system") {
        walk_blocks(arr, &active, &mut firing_rule_ids, true)
    } else {
        false
    };
    let mut messages_changed = false;
    if let Some(Value::Array(messages_arr)) = obj.get_mut("messages") {
        for msg in messages_arr.iter_mut() {
            if let Value::Object(msg_obj) = msg
                && let Some(Value::Array(arr)) = msg_obj.get_mut("content")
            {
                messages_changed |= walk_blocks(arr, &active, &mut firing_rule_ids, false);
            }
        }
    }

    if !system_changed && !messages_changed {
        return FilterOutcome::Unchanged;
    }

    let new_bytes = match splice_edit(raw, &value) {
        Ok(spliced) => spliced.bytes,
        Err(_) => return FilterOutcome::Unspliceable { firing_rule_ids },
    };

    let original_len = raw.len();
    let filtered_len = new_bytes.len();
    FilterOutcome::Rewrote {
        new_body: Bytes::from(new_bytes),
        original_len,
        filtered_len,
        firing_rule_ids,
    }
}

pub fn is_text_block(block: &Value) -> bool {
    block
        .get("type")
        .and_then(|v| v.as_str())
        .map(|t| t == "text")
        .unwrap_or(false)
}

pub fn anchor_matches_any_block(rule: &FilterRule, raw: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(raw) else {
        return false;
    };
    let Some(obj) = value.as_object() else {
        return false;
    };
    if let Some(Value::Array(arr)) = obj.get("system")
        && arr.iter().any(|b| block_text_matches(rule, b))
    {
        return true;
    }
    if let Some(Value::Array(messages)) = obj.get("messages") {
        for msg in messages {
            let Value::Object(msg_obj) = msg else {
                continue;
            };
            if let Some(Value::Array(arr)) = msg_obj.get("content")
                && arr.iter().any(|b| block_text_matches(rule, b))
            {
                return true;
            }
        }
    }
    false
}

fn block_text_matches(rule: &FilterRule, block: &Value) -> bool {
    if !is_text_block(block) {
        return false;
    }
    let text = block.get("text").and_then(|v| v.as_str()).unwrap_or("");
    block_matches(rule, text)
}
