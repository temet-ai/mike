use super::RepairOutcome;
use super::test_support::{EARLY_AGENT, LATE_AGENT, PROMPT_HEADER, Session, agent_call};
use crate::store::persistence::dispatch_instances_pairing_tests::launched;

#[tokio::test]
async fn repair_agents_requests_follow_the_prompt_that_started_their_agent() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    let mut first = s.request(903_001, "primary", "user_prompt", "look into the menu");
    first.tool_calls = vec![agent_call("tu-early")];
    s.capture(first).await?;
    let mut started = s.request(903_002, "primary", "tool_loop", "");
    started.tool_results_in_body = vec![launched("tu-early", EARLY_AGENT)];
    s.capture(started).await?;

    let mut typed = s.request(903_003, "subagent", "user_prompt", "and check the footer");
    typed.tool_calls = vec![agent_call("tu-late")];
    s.capture(typed).await?;
    let mut typed_loop = s.request(903_004, "subagent", "tool_loop", "");
    typed_loop.tool_results_in_body = vec![launched("tu-late", LATE_AGENT)];
    s.capture(typed_loop).await?;
    for (id, agent) in [(903_005, EARLY_AGENT), (903_006, LATE_AGENT)] {
        let mut worker = s.request(id, "subagent", "tool_loop", "");
        worker.claude_code_agent_id = Some(agent.to_string());
        s.capture(worker).await?;
    }
    s.capture(s.request(903_007, "primary", "user_prompt", "thanks"))
        .await?;
    assert_eq!(s.turn_start_of(903_003).await?, Some(903_001));

    let outcome = s.repair().await?;
    assert_eq!((outcome.relabelled, outcome.turns_opened), (2, 1));
    let mut starts = Vec::new();
    for id in 903_001..=903_007 {
        starts.push(s.turn_start_of(id).await?);
    }
    assert_eq!(
        starts,
        [
            903_001, 903_001, 903_003, 903_003, 903_001, 903_003, 903_007
        ]
        .map(Some),
        "each agent's request stays with the prompt whose call started that agent"
    );
    let instances: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agents.instances i JOIN sessions.sessions s ON s.id = i.session_id
          WHERE s.session_uuid = $1::text::uuid",
    )
    .bind(&s.uuid)
    .fetch_one(&s.handle.pool)
    .await?;
    assert_eq!(instances, 2, "only the two real agents are left");
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_prompt_typed_into_a_running_turn_gets_its_own_turn_once() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (id, turn_type, prompt) in [
        (903_101, "user_prompt", "run the tests"),
        (903_102, "tool_loop", ""),
        (903_103, "tool_loop", ""),
        (903_104, "tool_loop", ""),
        (903_105, "user_prompt", "good"),
    ] {
        let mut req = s.request(id, "primary", turn_type, prompt);
        let prompt_id = if id == 903_105 { "p-3" } else { "p-1" };
        req.request_headers = vec![(PROMPT_HEADER.into(), prompt_id.into())];
        s.capture(req).await?;
    }
    s.typed_as(&[903_103, 903_104], "p-2").await?;

    let outcome = s.repair().await?;
    assert_eq!(outcome.turns_opened, 1, "one prompt id opens one turn");
    assert_eq!(s.turn_start_of(903_102).await?, Some(903_101));
    assert_eq!(s.turn_start_of(903_103).await?, Some(903_103));
    assert_eq!(s.turn_start_of(903_104).await?, Some(903_103));
    assert_eq!(s.repair().await?, RepairOutcome::default());
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_session_with_an_open_turn_waits_for_a_later_run() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    s.capture(s.request(903_201, "primary", "user_prompt", "start"))
        .await?;
    s.capture(s.request(903_202, "subagent", "user_prompt", "stop doing that"))
        .await?;

    let waiting = s.repair().await?;
    assert_eq!((waiting.relabelled, waiting.turns_opened), (0, 0));
    assert_eq!(waiting.sessions_waiting.len(), 1);

    s.capture(s.request(903_203, "primary", "user_prompt", "next"))
        .await?;
    let done = s.repair().await?;
    assert_eq!((done.relabelled, done.turns_opened), (1, 1));
    assert_eq!(s.turn_start_of(903_202).await?, Some(903_202));
    s.db.cleanup().await?;
    Ok(())
}
