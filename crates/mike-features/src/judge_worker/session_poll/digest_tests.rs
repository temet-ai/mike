use super::digest::*;
use super::jev::exchanges::Exchange;

#[test]
fn judge_verdict_deserializes_from_json() -> anyhow::Result<()> {
    let json = r#"{
        "outcome": "success",
        "quality_score": 0.85,
        "rationale": "The session completed its task cleanly.",
        "overview": "The operator asked for a bug fix.\n\nThe session fixed it and added tests."
    }"#;
    let verdict: JudgeVerdict = serde_json::from_str(json)?;
    assert_eq!(verdict.outcome, "success");
    assert!((verdict.quality_score - 0.85).abs() < 0.001);
    assert_eq!(verdict.rationale, "The session completed its task cleanly.");
    assert_eq!(
        verdict.overview,
        "The operator asked for a bug fix.\n\nThe session fixed it and added tests."
    );
    Ok(())
}

#[test]
fn judge_verdict_deserializes_empty_overview() -> anyhow::Result<()> {
    let json = r#"{
        "outcome": "unknown",
        "quality_score": 0.0,
        "rationale": "There were no operator turns in this session.",
        "overview": ""
    }"#;
    let verdict: JudgeVerdict = serde_json::from_str(json)?;
    assert_eq!(verdict.overview, "");
    Ok(())
}

#[test]
fn outcome_code_mapping_is_correct() {
    assert_eq!(outcome_code_to_id("success"), 2);
    assert_eq!(outcome_code_to_id("partial"), 3);
    assert_eq!(outcome_code_to_id("failure"), 4);
    assert_eq!(outcome_code_to_id("unknown"), 1);
    assert_eq!(outcome_code_to_id("garbage"), 1);
}

fn said(message: &str, closing_reply: Option<&str>) -> Exchange {
    Exchange {
        opened_by: Some("operator".to_owned()),
        prompt_kind: Some("genuine".to_owned()),
        message: message.to_owned(),
        closed: true,
        closing_reply: closing_reply.map(str::to_owned),
        missing: closing_reply.is_none().then(|| "still_working".to_owned()),
        ..Exchange::default()
    }
}

#[test]
fn whole_digest_of_no_turns_says_so() {
    assert!(whole_digest(&[]).contains("No operator turns"));
}

#[test]
fn whole_digest_holds_every_message_and_closing_reply_and_says_why_one_is_missing() {
    let notice = Exchange {
        opened_by: Some("machine".to_owned()),
        prompt_kind: Some("task-notification".to_owned()),
        ..said(
            "<task-notification>build done</task-notification>",
            Some("It passed."),
        )
    };
    let digest = whole_digest(&[
        said("  do X  ", Some("  done X  ")),
        said("do Y", None),
        notice,
    ]);
    let expected = "SESSION TURN DIGEST\n\
===================\n\n\
--- Turn 1 (from: operator) ---\n\
PROMPT:\n\
do X\n\
\n\
ASSISTANT'S CLOSING REPLY:\n\
done X\n\
\n\
--- Turn 2 (from: operator) ---\n\
PROMPT:\n\
do Y\n\
\n\
NO CLOSING REPLY: the next message came while it worked\n\
\n\
--- Turn 3 (from: task notification) ---\n\
ASSISTANT'S CLOSING REPLY:\n\
It passed.\n\
\n";
    assert_eq!(digest, expected);
}

#[test]
fn whole_digest_leaves_out_and_shortens_nothing_of_a_long_session() {
    let reply = |turn: usize| format!("{} CLOSING-{turn}", "x".repeat(10_000));
    let session: Vec<Exchange> = (1..=60)
        .map(|turn| {
            said(
                &format!("ASK-{turn} {}", "p".repeat(500)),
                Some(&reply(turn)),
            )
        })
        .collect();
    let digest = whole_digest(&session);
    for (turn, exchange) in session.iter().enumerate() {
        assert!(digest.contains(&exchange.message), "ask {}", turn + 1);
        assert!(digest.contains(&reply(turn + 1)), "reply {}", turn + 1);
    }
    assert!(!digest.contains("omitted"));
}

#[test]
fn not_judged_is_an_unknown_outcome_with_the_reason() {
    let verdict = JudgeVerdict::not_judged("the session is too long");
    assert_eq!(verdict.outcome, "unknown");
    assert!(verdict.quality_unknown);
    assert!(verdict.rationale.contains("the session is too long"));
    assert!(verdict.overview.is_empty());
}

#[test]
fn judge_verdict_schema_is_valid_json() {
    let schema = judge_verdict_schema();
    assert!(schema.is_object());
    assert_eq!(schema["type"], "object");
    assert!(schema["properties"].is_object());
    assert!(schema["properties"]["outcome"].is_object());
    assert!(schema["properties"]["quality_score"].is_object());
    assert!(schema["properties"]["rationale"].is_object());
    assert!(schema["properties"]["overview"].is_object());
}

#[test]
fn judge_verdict_schema_requires_overview() {
    let schema = judge_verdict_schema();
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        required.contains(&"overview"),
        "overview must be a required field; got: {required:?}"
    );
}

#[test]
fn judge_verdict_schema_requires_topics_and_learnings() {
    let schema = judge_verdict_schema();
    assert!(schema["properties"]["topics"].is_object());
    assert!(schema["properties"]["learnings"].is_object());
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        required.contains(&"topics") && required.contains(&"learnings"),
        "topics and learnings must be required fields; got: {required:?}"
    );
}

#[test]
fn judge_verdict_deserializes_topics_and_learnings() -> anyhow::Result<()> {
    let json = r#"{
        "outcome": "success",
        "quality_score": 0.85,
        "rationale": "Shipped cleanly.",
        "overview": "Goal.\n\nOutcome.",
        "topics": ["session judge", "embeddings"],
        "learnings": ["the digest must include related sessions"]
    }"#;
    let verdict: JudgeVerdict = serde_json::from_str(json)?;
    assert_eq!(verdict.topics, vec!["session judge", "embeddings"]);
    assert_eq!(
        verdict.learnings,
        vec!["the digest must include related sessions"]
    );
    Ok(())
}

#[test]
fn judge_verdict_defaults_topics_and_learnings_when_absent() -> anyhow::Result<()> {
    let json = r#"{
        "outcome": "success",
        "quality_score": 0.85,
        "rationale": "Shipped cleanly.",
        "overview": "Goal.\n\nOutcome."
    }"#;
    let verdict: JudgeVerdict = serde_json::from_str(json)?;
    assert!(verdict.topics.is_empty());
    assert!(verdict.learnings.is_empty());
    Ok(())
}

#[test]
fn build_related_sessions_block_empty_when_no_neighbours() {
    assert_eq!(build_related_sessions_block(&[]), "");
}

#[test]
fn build_related_sessions_block_includes_title_and_learning() -> anyhow::Result<()> {
    let related = vec![RelatedSessionContext {
        title: Some("Fix the mailbox stranding bug".to_string()),
        last_seen: chrono::DateTime::parse_from_rfc3339("2026-08-30T12:00:00Z")?
            .with_timezone(&chrono::Utc),
        outcome: Some("success".to_string()),
        similarity: 0.8123,
        overview: Some("Goal.\n\nOutcome.".to_string()),
        learnings: vec!["mailbox delivery must ack before the sender clears".to_string()],
    }];
    let block = build_related_sessions_block(&related);
    assert!(
        block.contains("Fix the mailbox stranding bug"),
        "neighbour title must appear in the block; got: {block}"
    );
    assert!(
        block.contains("mailbox delivery must ack before the sender clears"),
        "neighbour learning must appear in the block; got: {block}"
    );
    assert!(
        block.contains("0.81"),
        "similarity must be formatted to two decimals; got: {block}"
    );
    assert!(
        block.contains("2026-08-30"),
        "last-seen date must appear in the block; got: {block}"
    );
    assert!(
        block
            .to_lowercase()
            .contains("name that session by its title"),
        "the block must instruct the judge to name a continued/repeated/corrected \
         session by title; got: {block}"
    );
    Ok(())
}

#[test]
fn build_related_sessions_block_caps_overview_and_drops_low_similarity() -> anyhow::Result<()> {
    let last_seen =
        chrono::DateTime::parse_from_rfc3339("2026-08-30T12:00:00Z")?.with_timezone(&chrono::Utc);
    let related: Vec<RelatedSessionContext> = (0..5)
        .map(|i| RelatedSessionContext {
            title: Some(format!("neighbour session {i}")),
            last_seen,
            outcome: Some("success".to_string()),
            similarity: 0.9 - (f64::from(i) * 0.1),
            overview: Some("x".repeat(3_000)),
            learnings: vec!["y".repeat(500)],
        })
        .collect();

    let block = build_related_sessions_block(&related);

    assert!(
        block.len() <= RELATED_SESSIONS_BLOCK_MAX_CHARS,
        "block must respect the whole-block cap; got {} chars",
        block.len()
    );
    assert!(
        block.contains("neighbour session 0"),
        "the highest-similarity neighbour must survive dropping; got: {block}"
    );
    assert!(
        !block.contains("neighbour session 4"),
        "the lowest-similarity neighbour must be dropped when the block would overflow; \
         got: {block}"
    );
    for line in block.lines() {
        if let Some(overview) = line.strip_prefix("  Overview: ") {
            assert!(
                overview.chars().count() <= RELATED_SESSION_OVERVIEW_MAX_CHARS,
                "overview must be capped at {RELATED_SESSION_OVERVIEW_MAX_CHARS} chars; \
                 got {} chars",
                overview.chars().count()
            );
        }
        if let Some(learning) = line.strip_prefix("    - ") {
            assert!(
                learning.chars().count() <= RELATED_SESSION_LEARNING_MAX_CHARS,
                "learning must be capped at {RELATED_SESSION_LEARNING_MAX_CHARS} chars; \
                 got {} chars",
                learning.chars().count()
            );
        }
    }
    Ok(())
}
