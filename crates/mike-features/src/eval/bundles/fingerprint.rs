use crate::analysis::judge::build_judge_user_message;
use crate::judge_worker::session_poll::jev::exchanges::Exchange;
use crate::judge_worker::session_poll_digest::whole_digest;
use crate::store::persistence::JudgeCandidateRow;

use super::sha256_hex;

const SEPARATOR: &str = "\u{1e}";

pub fn probe_sha256(outputs: &[String]) -> String {
    sha256_hex(outputs.join(SEPARATOR).as_bytes())
}

fn candidate(
    turn_id: i64,
    prompt: String,
    text: String,
    calls: i32,
    errors: i32,
) -> JudgeCandidateRow {
    JudgeCandidateRow {
        turn_id,
        user_prompt: prompt,
        final_assistant_text: text,
        tool_call_count: calls,
        tool_error_count: errors,
    }
}

pub fn turn_judge_candidates() -> Vec<JudgeCandidateRow> {
    vec![
        candidate(
            1,
            "add a retry to the http client".to_owned(),
            "Added the retry with backoff; the tests pass.".to_owned(),
            4,
            0,
        ),
        candidate(
            2,
            "rework the importer so it streams. ".repeat(180),
            "Streaming importer landed. Every step ran the suite. ".repeat(230),
            40,
            3,
        ),
        candidate(3, "and the docs?".to_owned(), String::new(), 0, 0),
    ]
}

pub fn turn_judge_probe() -> String {
    let outputs: Vec<String> = turn_judge_candidates()
        .iter()
        .map(build_judge_user_message)
        .collect();
    probe_sha256(&outputs)
}

pub fn session_exchanges() -> Vec<Exchange> {
    (0..40)
        .map(|i| Exchange {
            opened_by: Some("operator".to_owned()),
            prompt_kind: Some("genuine".to_owned()),
            message: format!("step {i}: continue the migration"),
            closed: true,
            closing_reply: (i % 7 != 0).then(|| format!("Finished step {i}. ").repeat(20)),
            missing: (i % 7 == 0).then(|| "still_working".to_owned()),
            ..Exchange::default()
        })
        .collect()
}

pub fn session_judge_probe() -> String {
    let outputs = vec![whole_digest(&session_exchanges()), whole_digest(&[])];
    probe_sha256(&outputs)
}

pub fn steerer_probe(trigger_point: &str) -> String {
    sha256_hex(crate::steerer::fleet::steerer_input_probe(trigger_point).as_bytes())
}

pub fn gate_probe(pattern: &str) -> String {
    sha256_hex(crate::steerer::fleet::steerer_gate_probe(pattern).as_bytes())
}
