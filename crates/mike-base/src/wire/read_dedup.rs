use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct DedupIndexEntry {
    pub tool_use_id: String,
    pub timestamp: DateTime<Utc>,
    pub byte_len: u64,
    pub content_len: usize,
}

pub type SessionDedupIndex = HashMap<(String, String), DedupIndexEntry>;

#[derive(Debug, Clone, Default)]
pub struct PathDedupStats {
    pub hit_count: u64,
    pub would_save_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SessionDedupStats {
    pub hit_count: u64,
    pub would_save_bytes: u64,
    pub read_bytes_total: u64,
    pub per_path: HashMap<String, PathDedupStats>,
}

#[derive(Debug, Clone)]
pub struct DedupHit {
    pub file_path: String,
    pub prior_tool_use_id: String,
    pub prior_timestamp: DateTime<Utc>,
    pub byte_len: u64,
}

enum ToolShape<'a> {
    ReadLike(String),
    Invalidates(String),
    BashCommand(&'a str),
    Irrelevant,
}

fn classify<'a>(name: &str, input: &'a Value) -> ToolShape<'a> {
    match name {
        "Read" => match input.get("file_path").and_then(Value::as_str) {
            Some(p) => ToolShape::ReadLike(p.to_owned()),
            None => ToolShape::Irrelevant,
        },
        "Edit" | "Write" | "NotebookEdit" => match input.get("file_path").and_then(Value::as_str) {
            Some(p) => ToolShape::Invalidates(p.to_owned()),
            None => ToolShape::Irrelevant,
        },
        "Bash" => match input.get("command").and_then(Value::as_str) {
            Some(command) => match parse_cat_path(command) {
                Some(path) => ToolShape::ReadLike(path),
                None => ToolShape::BashCommand(command),
            },
            None => ToolShape::Irrelevant,
        },
        _ => ToolShape::Irrelevant,
    }
}

fn parse_cat_path(command: &str) -> Option<String> {
    let rest = command.trim().strip_prefix("cat ")?.trim();
    let path = rest.strip_prefix("-n ").unwrap_or(rest).trim();
    if path.is_empty() || path.contains(['|', '>', '<', '&', ';', ' ']) {
        return None;
    }
    Some(path.trim_matches('"').trim_matches('\'').to_owned())
}

fn invalidate_path(index: &mut SessionDedupIndex, file_path: &str) {
    index.retain(|(path, _), _| path != file_path);
}

const MAX_DEDUP_INDEX_ENTRIES_PER_SESSION: usize = 2_000;

fn enforce_cap(index: &mut SessionDedupIndex) {
    if index.len() <= MAX_DEDUP_INDEX_ENTRIES_PER_SESSION {
        return;
    }
    if let Some(oldest_key) = index
        .iter()
        .min_by_key(|(_, entry)| entry.timestamp)
        .map(|(key, _)| key.clone())
    {
        index.remove(&oldest_key);
    }
}

pub fn stub_text(hit: &DedupHit) -> String {
    format!(
        "[proxy: duplicate read suppressed — {file_path} unchanged since tool_use_id \
         {prior_tool_use_id} at {prior_timestamp}, which already returned this content in \
         this session. Refer to that turn's result. If you need to re-verify, re-issue with \
         force=true or after editing the file.]",
        file_path = hit.file_path,
        prior_tool_use_id = hit.prior_tool_use_id,
        prior_timestamp = hit.prior_timestamp.to_rfc3339(),
    )
}

fn index_tool_uses(blocks: &[Value]) -> HashMap<&str, (&str, &Value)> {
    let mut use_by_id: HashMap<&str, (&str, &Value)> = HashMap::new();
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
            continue;
        }
        let Some(id) = block.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(name) = block.get("name").and_then(Value::as_str) else {
            continue;
        };
        use_by_id.insert(id, (name, block.get("input").unwrap_or(&Value::Null)));
    }
    use_by_id
}

struct FoldCtx<'a> {
    index: &'a mut SessionDedupIndex,
    stats: &'a mut SessionDedupStats,
    now: DateTime<Utc>,
    armed: bool,
}

fn content_sha(content: &Value) -> Option<(String, u64)> {
    let bytes = serde_json::to_vec(content).ok()?;
    Some((hex::encode(Sha256::digest(&bytes)), bytes.len() as u64))
}

fn content_len(content: &Value) -> usize {
    match content {
        Value::String(text) => text.len(),
        other => other.to_string().len(),
    }
}

fn record_read_like(
    file_path: String,
    block: &Value,
    tool_use_id: &str,
    ctx: &mut FoldCtx<'_>,
) -> (Option<DedupHit>, Option<String>) {
    let content = block.get("content").unwrap_or(&Value::Null);
    let Some((sha, byte_len)) = content_sha(content) else {
        return (None, None);
    };

    ctx.stats.read_bytes_total += byte_len;
    let path_stats = ctx.stats.per_path.entry(file_path.clone()).or_default();
    let key = (file_path.clone(), sha);
    let Some(prior) = ctx.index.get(&key) else {
        ctx.index.insert(
            key,
            DedupIndexEntry {
                tool_use_id: tool_use_id.to_owned(),
                timestamp: ctx.now,
                byte_len,
                content_len: content_len(content),
            },
        );
        enforce_cap(ctx.index);
        return (None, None);
    };
    let hit = DedupHit {
        file_path,
        prior_tool_use_id: prior.tool_use_id.clone(),
        prior_timestamp: prior.timestamp,
        byte_len: prior.byte_len,
    };
    ctx.stats.hit_count += 1;
    ctx.stats.would_save_bytes += byte_len;
    path_stats.hit_count += 1;
    path_stats.would_save_bytes += byte_len;
    let stub = ctx.armed.then(|| stub_text(&hit));
    (Some(hit), stub)
}

fn is_whole_conversation(body: &Value) -> bool {
    body.pointer("/thread/type").and_then(Value::as_str) != Some("continue")
}

const SHORT_CONTENT: usize = 1_024;

fn still_holds(content: &Value, sha: &str, entry: &DedupIndexEntry) -> bool {
    content_len(content) == entry.content_len
        && (entry.content_len > SHORT_CONTENT
            || content_sha(content).is_some_and(|(held, _)| held == sha))
}

fn forget_reads_missing_from(body: &Value, index: &mut SessionDedupIndex) {
    if index.is_empty() {
        return;
    }
    let held: HashMap<&str, &Value> = body
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|message| message.get("content")?.as_array())
        .flatten()
        .filter_map(|block| Some((block.get("tool_use_id")?.as_str()?, block.get("content")?)))
        .collect();
    index.retain(|(_, sha), entry| {
        held.get(entry.tool_use_id.as_str())
            .is_some_and(|content| still_holds(content, sha, entry))
    });
}

fn invalidate_paths_in_command(index: &mut SessionDedupIndex, command: &str) {
    let stale: Vec<String> = index
        .keys()
        .map(|(path, _)| path.clone())
        .filter(|path| command.contains(path.as_str()))
        .collect();
    for path in stale {
        invalidate_path(index, &path);
    }
}

fn fold_tool_results(
    tool_results: &[Value],
    use_by_id: &HashMap<&str, (&str, &Value)>,
    ctx: &mut FoldCtx<'_>,
) -> (Vec<DedupHit>, Vec<(usize, String)>) {
    let mut hits = Vec::new();
    let mut stub_targets: Vec<(usize, String)> = Vec::new();
    for (content_index, block) in tool_results.iter().enumerate() {
        if block.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        let Some(tool_use_id) = block.get("tool_use_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(&(name, input)) = use_by_id.get(tool_use_id) else {
            continue;
        };

        match classify(name, input) {
            ToolShape::Invalidates(file_path) => invalidate_path(ctx.index, &file_path),
            ToolShape::BashCommand(command) => invalidate_paths_in_command(ctx.index, command),
            ToolShape::ReadLike(file_path) => {
                let (hit, stub) = record_read_like(file_path, block, tool_use_id, ctx);
                if let Some(hit) = hit {
                    if let Some(stub) = stub {
                        stub_targets.push((content_index, stub));
                    }
                    hits.push(hit);
                }
            }
            ToolShape::Irrelevant => {}
        }
    }
    (hits, stub_targets)
}

fn splice_stub_targets(
    body: &Value,
    user_msg_index: usize,
    stub_targets: &[(usize, String)],
) -> Option<Value> {
    if stub_targets.is_empty() {
        return None;
    }
    let mut new_body = body.clone();
    for (content_index, stub) in stub_targets {
        let pointer = format!("/messages/{user_msg_index}/content/{content_index}/content");
        if let Some(slot) = new_body.pointer_mut(&pointer) {
            *slot = Value::String(stub.clone());
        }
    }
    Some(new_body)
}

pub struct DedupInput<'a> {
    pub body: &'a Value,
    pub continued_reply: Option<&'a Value>,
}

impl<'a> DedupInput<'a> {
    #[cfg(any(test, feature = "test-seams"))]
    pub fn whole_body(body: &'a Value) -> Self {
        Self {
            body,
            continued_reply: None,
        }
    }
}

struct LastTurn<'a> {
    user_msg_index: usize,
    use_by_id: HashMap<&'a str, (&'a str, &'a Value)>,
    results: &'a [Value],
}

fn last_turn(input: DedupInput<'_>) -> Option<LastTurn<'_>> {
    let msgs = crate::extract::request::messages_ignoring_trailing_system(input.body)?;
    let user_msg_index = msgs.len().checked_sub(1)?;
    let assistant_msg = match user_msg_index.checked_sub(1) {
        Some(i) => &msgs[i],
        None => input.continued_reply?,
    };
    let user_msg = &msgs[user_msg_index];
    if assistant_msg.get("role").and_then(Value::as_str) != Some("assistant")
        || user_msg.get("role").and_then(Value::as_str) != Some("user")
    {
        return None;
    }
    let use_by_id = index_tool_uses(assistant_msg.get("content")?.as_array()?);
    let results = user_msg.get("content")?.as_array()?;
    (!use_by_id.is_empty()).then_some(LastTurn {
        user_msg_index,
        use_by_id,
        results,
    })
}

fn fold(
    input: DedupInput<'_>,
    index: &mut SessionDedupIndex,
    stats: &mut SessionDedupStats,
    now: DateTime<Utc>,
    armed: bool,
) -> (Vec<DedupHit>, Option<Value>) {
    let body = input.body;
    if is_whole_conversation(body) {
        forget_reads_missing_from(body, index);
    }
    let Some(turn) = last_turn(input) else {
        return (Vec::new(), None);
    };
    index.retain(|_, entry| !turn.use_by_id.contains_key(entry.tool_use_id.as_str()));

    let mut ctx = FoldCtx {
        index,
        stats,
        now,
        armed,
    };
    let (hits, stub_targets) = fold_tool_results(turn.results, &turn.use_by_id, &mut ctx);
    let rewritten = splice_stub_targets(body, turn.user_msg_index, &stub_targets);
    (hits, rewritten)
}

pub fn invalidate_edited(input: DedupInput<'_>, index: &mut SessionDedupIndex) {
    let Some(turn) = last_turn(input) else {
        return;
    };
    for (name, tool_input) in turn.use_by_id.into_values() {
        match classify(name, tool_input) {
            ToolShape::Invalidates(file_path) => invalidate_path(index, &file_path),
            ToolShape::BashCommand(command) => invalidate_paths_in_command(index, command),
            ToolShape::ReadLike(_) | ToolShape::Irrelevant => {}
        }
    }
}

pub fn observe(
    input: DedupInput<'_>,
    index: &mut SessionDedupIndex,
    stats: &mut SessionDedupStats,
    now: DateTime<Utc>,
) -> Vec<DedupHit> {
    fold(input, index, stats, now, false).0
}

pub fn rewrite(
    input: DedupInput<'_>,
    index: &mut SessionDedupIndex,
    stats: &mut SessionDedupStats,
    now: DateTime<Utc>,
) -> (Vec<DedupHit>, Option<Value>) {
    fold(input, index, stats, now, true)
}

#[cfg(test)]
#[path = "read_dedup_tests_support.rs"]
pub mod tests_support;

#[cfg(test)]
#[path = "read_dedup_tests_observe.rs"]
pub mod tests_observe;

#[cfg(test)]
#[path = "read_dedup_tests_reachable.rs"]
pub mod tests_reachable;

#[cfg(test)]
#[path = "read_dedup_tests_thread.rs"]
pub mod tests_thread;

#[cfg(test)]
#[path = "read_dedup_tests_rewrite.rs"]
pub mod tests_rewrite;
