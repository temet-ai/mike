use serde::Deserialize;
use serde_json::{Value, json};

use super::jev::exchanges::Exchange;
use crate::analysis::judge::truncate_chars_tail;

#[derive(Debug, Deserialize, serde::Serialize)]
pub struct JudgeVerdict {
    pub outcome: String,
    pub quality_score: f64,
    #[serde(skip)]
    pub quality_unknown: bool,
    pub rationale: String,
    pub overview: String,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub learnings: Vec<String>,
}

pub fn outcome_code_to_id(code: &str) -> i64 {
    match code {
        "success" => 2,
        "partial" => 3,
        "failure" => 4,
        _ => 1,
    }
}

pub use crate::settings::judge_prompts::SESSION_JUDGE_SYSTEM_PROMPT;

pub fn judge_verdict_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "outcome": {
                "type": "string",
                "enum": ["success", "partial", "failure", "unknown"],
                "description": "Overall outcome of the session."
            },
            "quality_score": {
                "type": "number",
                "minimum": 0.0,
                "maximum": 1.0,
                "description": "Quality score in [0.0, 1.0] to three decimal places."
            },
            "rationale": {
                "type": "string",
                "description": "Short factual rationale for the verdict (1–3 sentences)."
            },
            "overview": {
                "type": "string",
                "description": "Narrative overview in exactly two paragraphs separated by a \
    blank line, no heading or bullets: paragraph one is what the session set out to do, \
    paragraph two is where it landed. Empty string when there is no material to summarize."
            },
            "topics": {
                "type": "array",
                "items": { "type": "string" },
                "maxItems": 5,
                "description": "3-5 short lower-case topic labels for this session. Empty \
    array only when there is no material to summarize."
            },
            "learnings": {
                "type": "array",
                "items": { "type": "string" },
                "maxItems": 5,
                "description": "0-5 durable claims this session established, learned, or \
    corrected. Empty array when nothing durable came out of the session."
            }
        },
        "required": ["outcome", "quality_score", "rationale", "overview", "topics", "learnings"],
        "additionalProperties": false
    })
}

impl JudgeVerdict {
    pub fn not_judged(why: &str) -> Self {
        Self {
            outcome: "unknown".to_owned(),
            quality_score: 0.0,
            quality_unknown: true,
            rationale: format!("Not judged: {why}."),
            overview: String::new(),
            topics: Vec::new(),
            learnings: Vec::new(),
        }
    }
}

pub fn whole_digest(exchanges: &[Exchange]) -> String {
    if exchanges.is_empty() {
        return "No operator turns found in this session.".to_owned();
    }
    let mut out = "SESSION TURN DIGEST\n===================\n\n".to_owned();
    for (at, exchange) in exchanges.iter().enumerate() {
        push_exchange(&mut out, at + 1, exchange);
    }
    out
}

fn push_exchange(out: &mut String, number: usize, exchange: &Exchange) {
    out.push_str(&format!(
        "--- Turn {number} (from: {}) ---\n",
        exchange.sender()
    ));
    if exchange.asks() {
        out.push_str(&format!("PROMPT:\n{}\n\n", exchange.message.trim()));
    }
    match &exchange.closing_reply {
        Some(reply) => out.push_str(&format!("ASSISTANT'S CLOSING REPLY:\n{}\n\n", reply.trim())),
        None => out.push_str(&format!(
            "NO CLOSING REPLY: {}\n\n",
            exchange.why_no_reply()
        )),
    }
}

pub struct RelatedSessionContext {
    pub title: Option<String>,
    pub last_seen: chrono::DateTime<chrono::Utc>,
    pub outcome: Option<String>,
    pub similarity: f64,
    pub overview: Option<String>,
    pub learnings: Vec<String>,
}

pub const RELATED_SESSION_OVERVIEW_MAX_CHARS: usize = 1_200;

pub const RELATED_SESSION_LEARNING_MAX_CHARS: usize = 300;

pub const RELATED_SESSIONS_BLOCK_MAX_CHARS: usize = 6_000;

pub fn build_related_sessions_block(related: &[RelatedSessionContext]) -> String {
    if related.is_empty() {
        return String::new();
    }
    const HEADER: &str = "\nRELATED SESSIONS\n=================\n\n";
    const FOOTER: &str = "If this session continues, repeats, or corrects the work of one of \
         the related sessions above, say so in the overview and name that session by its \
         title.\n";

    let mut entries: Vec<(usize, f64, String)> = related
        .iter()
        .enumerate()
        .map(|(i, r)| (i, r.similarity, render_related_session_entry(r)))
        .collect();

    let mut total: usize =
        HEADER.len() + FOOTER.len() + entries.iter().map(|(_, _, e)| e.len()).sum::<usize>();
    while entries.len() > 1 && total > RELATED_SESSIONS_BLOCK_MAX_CHARS {
        let mut drop_at = 0;
        for (i, &(_, similarity, _)) in entries.iter().enumerate() {
            if similarity < entries[drop_at].1 {
                drop_at = i;
            }
        }
        let (_, _, dropped) = entries.remove(drop_at);
        total -= dropped.len();
    }
    entries.sort_by_key(|&(original_pos, _, _)| original_pos);

    let mut out = String::with_capacity(total);
    out.push_str(HEADER);
    for (_, _, entry) in &entries {
        out.push_str(entry);
    }
    out.push_str(FOOTER);
    out
}

fn render_related_session_entry(r: &RelatedSessionContext) -> String {
    let mut out = String::with_capacity(256);
    let title = r.title.as_deref().unwrap_or("(untitled session)");
    let outcome = r.outcome.as_deref().unwrap_or("unknown");
    out.push_str(&format!(
        "- \"{title}\" (last seen {}, outcome: {outcome}, similarity {:.2})\n",
        r.last_seen.format("%Y-%m-%d"),
        r.similarity
    ));
    if let Some(overview) = r.overview.as_deref().filter(|o| !o.trim().is_empty()) {
        out.push_str("  Overview: ");
        out.push_str(truncate_chars_tail(
            overview.trim(),
            RELATED_SESSION_OVERVIEW_MAX_CHARS,
        ));
        out.push('\n');
    }
    if !r.learnings.is_empty() {
        out.push_str("  Learnings:\n");
        for learning in &r.learnings {
            out.push_str("    - ");
            out.push_str(truncate_chars_tail(
                learning,
                RELATED_SESSION_LEARNING_MAX_CHARS,
            ));
            out.push('\n');
        }
    }
    out.push('\n');
    out
}
