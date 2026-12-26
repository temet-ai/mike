use serde_json::{Value, json};
use uuid::Uuid;

use crate::proxy::responses_capture::conversation_test_support::{Codex, EXEC, TUI, message};

fn turn(prompt: &str, opened_by: &str, requests: i64) -> (String, String, i64) {
    (prompt.into(), opened_by.into(), requests)
}

#[tokio::test]
async fn a_typed_prompt_opens_a_turn_that_holds_its_tools_and_answer() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex
        .history
        .push(message("user", "turn-1", "what is in this folder?"));
    let call = format!("call_{}", Uuid::new_v4());
    codex
        .send(
            "turn-1",
            200,
            &[json!({"type": "custom_tool_call", "call_id": call, "name": "exec", "input": "ls"})],
        )
        .await?;
    codex
        .history
        .push(json!({"type": "custom_tool_call_output", "call_id": call,
        "output": [{"type": "input_text", "text": "a.txt"}]}));
    codex
        .send(
            "turn-1",
            200,
            &[message("assistant", "turn-1", "One file.")],
        )
        .await?;
    codex.asks("turn-2", "thanks", "Welcome.").await?;

    assert_eq!(
        codex.turns().await?,
        [
            turn("what is in this folder?", "operator", 2),
            turn("thanks", "operator", 1)
        ]
    );
    let closed: (Option<String>, i64, Vec<String>) = sqlx::query_as(
        "SELECT t.final_assistant_text, t.tool_call_count, t.tools_used
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1 AND t.closed_at IS NOT NULL",
    )
    .bind(codex.session)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(closed, (Some("One file.".into()), 1, vec!["exec".into()]));
    let output: Value = sqlx::query_scalar(
        "SELECT res.content FROM tools.results res JOIN tools.uses u ON u.id = res.tool_use_id
          WHERE u.wire_tool_use_id = $1",
    )
    .bind(&call)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(output, json!([{"type": "text", "text": "a.txt"}]));
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT k.code FROM prompt_kinds.classifications c
           JOIN prompt_kinds.kinds k ON k.id = c.kind_id
           JOIN sessions.sessions s ON s.id = c.session_id WHERE s.session_uuid = $1",
    )
    .bind(codex.session)
    .fetch_all(codex.harness.persist.pool())
    .await?;
    assert_eq!(kinds, ["operator", "operator"]);
    assert_eq!(
        codex.session_row().await?,
        (
            "interactive".into(),
            Some("person".into()),
            Some("codex".into())
        )
    );
    Ok(())
}

fn said(phase: &str, turn: &str, text: &str) -> Value {
    let mut said = message("assistant", turn, text);
    said["phase"] = phase.into();
    said
}

#[tokio::test]
async fn commentary_is_kept_and_is_no_part_of_the_final_answer() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex
        .history
        .push(message("user", "turn-1", "why did it stop?"));
    let mixed = [
        said("commentary", "turn-1", "I read the log."),
        said("final_answer", "turn-1", "The disk was full."),
    ];
    codex.send("turn-1", 200, &mixed).await?;
    codex.history.push(message("user", "turn-2", "free it"));
    let working = [said("commentary", "turn-2", "I look for old builds.")];
    codex.send("turn-2", 200, &working).await?;

    let closings: Vec<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT c.answer, c.missing, c.last_words
           FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          CROSS JOIN LATERAL memory.turn_closings(ARRAY[t.id]) c
          WHERE s.session_uuid = $1 ORDER BY t.id",
    )
    .bind(codex.session)
    .fetch_all(codex.harness.persist.pool())
    .await?;
    assert_eq!(
        closings,
        [
            (Some("The disk was full.".into()), None, None),
            (
                None,
                Some("still_working".into()),
                Some("I look for old builds.".into())
            ),
        ]
    );
    let kept: Vec<(Option<String>, String)> = sqlx::query_as(
        "SELECT b.phase, b.content
           FROM responses.stream_blocks b JOIN sessions.sessions s ON s.id = b.session_id
          WHERE s.session_uuid = $1 ORDER BY b.request_id, b.seq_ord",
    )
    .bind(codex.session)
    .fetch_all(codex.harness.persist.pool())
    .await?;
    let commentary = Some("commentary".to_owned());
    assert_eq!(
        kept,
        [
            (commentary.clone(), "I read the log.".into()),
            (Some("final_answer".into()), "The disk was full.".into()),
            (commentary, "I look for old builds.".into()),
        ]
    );
    let everything: Option<String> = sqlx::query_scalar(
        "SELECT t.final_assistant_text FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1 AND t.closed_at IS NOT NULL",
    )
    .bind(codex.session)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(
        everything.as_deref(),
        Some("I read the log.\n\nThe disk was full.")
    );
    Ok(())
}

#[tokio::test]
async fn a_prompt_sent_again_after_a_failed_answer_opens_one_turn() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex.history.push(message("user", "turn-1", "hello"));
    codex.send("turn-1", 503, &[]).await?;
    codex
        .send("turn-1", 200, &[message("assistant", "turn-1", "Hi.")])
        .await?;
    assert_eq!(codex.turns().await?, [turn("hello", "operator", 2)]);
    codex.asks("turn-2", "hello", "Hi again.").await?;
    assert_eq!(codex.turns().await?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn codex_exec_is_recorded_as_a_programs_session() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(EXEC).await? else {
        return Ok(());
    };
    codex.asks("turn-1", "do one round", "Done.").await?;
    assert_eq!(codex.turns().await?, [turn("do one round", "launcher", 1)]);
    assert_eq!(
        codex.session_row().await?,
        (
            "print".into(),
            Some("other_program".into()),
            Some("codex".into())
        )
    );
    Ok(())
}

#[tokio::test]
async fn a_launchers_first_prompt_is_not_the_operators() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex.cwd = "/work/app/.claude/worktrees/issue-6".into();
    codex.asks("turn-1", "review issue 6", "PASS").await?;
    codex.asks("turn-2", "are you sure?", "Yes.").await?;
    assert_eq!(
        codex.turns().await?,
        [
            turn("review issue 6", "launcher", 1),
            turn("are you sure?", "operator", 1)
        ]
    );
    let (kind, launcher, _) = codex.session_row().await?;
    assert_eq!(
        (kind.as_str(), launcher.as_deref()),
        ("stage", Some("temet_work"))
    );
    Ok(())
}

#[tokio::test]
async fn a_subagents_thread_opens_no_turn() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex.source = "subagent";
    codex
        .asks("turn-1", "look into the parser", "Done.")
        .await?;
    assert_eq!(codex.turns().await?, []);
    assert_eq!(codex.session_row().await?.0, "codex");
    Ok(())
}
