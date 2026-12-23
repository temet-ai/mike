use chrono::Duration;

use super::test_support::{LATE_AGENT, Session, agent_call, search_row};
use crate::store::models::RequestStatus;
use crate::store::persistence::dispatch_instances_pairing_tests::launched;

#[tokio::test]
async fn repair_prompt_after_an_idle_end_leaves_that_end_and_goes_idle_itself() -> anyhow::Result<()>
{
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    s.capture(s.request_of("p-1", 903_301, "primary", "start"))
        .await?;
    s.end_turn(903_301, 302).await?;
    s.capture(s.request_of("p-9", 903_310, "subagent", "and the header"))
        .await?;
    let mut in_loop = s.request_of("p-1", 903_311, "primary", "");
    in_loop.tool_calls = vec![agent_call("tu-idle")];
    s.capture(in_loop).await?;
    let mut started = s.request_of("p-1", 903_312, "primary", "");
    started.tool_results_in_body = vec![launched("tu-idle", LATE_AGENT)];
    s.capture(started).await?;
    for id in [903_313, 903_314] {
        let mut worker = s.request(id, "subagent", "tool_loop", "");
        worker.claude_code_agent_id = Some(LATE_AGENT.to_string());
        s.capture(worker).await?;
    }
    s.typed_as(&[903_311, 903_312], "p-2").await?;
    s.capture(s.request_of("p-3", 903_950, "primary", "back again"))
        .await?;
    sqlx::query(
        "UPDATE requests.requests
            SET created_at = created_at + interval '30 minutes',
                completed_at = completed_at + interval '30 minutes'
          WHERE id = 903950",
    )
    .execute(&s.handle.pool)
    .await?;
    sqlx::query("UPDATE requests.requests SET operator_turn_id = NULL WHERE id = 903314")
        .execute(&s.handle.pool)
        .await?;
    assert_eq!(s.turn_start_of(903_313).await?, Some(903_301));

    let outcome = s.repair().await?;
    assert_eq!((outcome.turns_opened, outcome.turns_shortened), (2, 1));
    let idle = 314 + 30 * 60;
    assert_eq!(s.end_of(903_301).await?, (903_301, 302, None));
    assert_eq!(s.end_of(903_310).await?, (903_310, 311, Some(903_311)));
    assert_eq!(s.end_of(903_311).await?, (903_312, idle, None));
    for id in [903_313, 903_314] {
        assert_eq!(
            s.turn_start_of(id).await?,
            Some(903_311),
            "the agent follows the prompt whose call started it, off the ended turn or off none"
        );
    }
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_two_runs_at_once_cut_the_turn_that_was_running_once() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (id, origin, turn_type, prompt) in [
        (903_401, "primary", "user_prompt", "first"),
        (903_402, "primary", "user_prompt", "second"),
        (903_403, "subagent", "user_prompt", "and the footer"),
        (903_404, "primary", "user_prompt", "third"),
        (903_405, "subagent", "tool_loop", ""),
        (903_406, "primary", "user_prompt", "fourth"),
    ] {
        s.capture(s.request(id, origin, turn_type, prompt)).await?;
    }
    s.hang_on(&[903_403, 903_405], 903_401).await?;
    s.end_turn(903_401, 402).await?;
    s.end_turn(903_402, 404).await?;
    s.end_turn(903_404, 406).await?;
    s.end_turn(903_406, 407).await?;
    for (start, kind) in [
        (903_401, "turn_prompt"),
        (903_401, "turn_ending"),
        (903_402, "turn_prompt"),
        (903_402, "turn_ending"),
        (903_406, "turn_prompt"),
    ] {
        search_row(&s, start, kind).await?;
    }

    let page = s
        .handle
        .mislabelled_prompts_page(s.window(), (s.window().0, 0), 100)
        .await?;
    let (one, other) = tokio::try_join!(
        s.handle.repair_typed_prompts(&page.prompts),
        s.handle.repair_typed_prompts(&page.prompts),
    )?;
    assert_eq!(one.turns_opened + other.turns_opened, 1);
    assert_eq!(one.relabelled + other.relabelled, 2);
    assert_eq!(s.end_of(903_401).await?, (903_401, 402, Some(903_402)));
    assert_eq!(s.end_of(903_402).await?, (903_402, 403, Some(903_403)));
    assert_eq!(s.end_of(903_403).await?, (903_403, 404, Some(903_404)));
    assert_eq!(s.end_of(903_404).await?, (903_405, 406, Some(903_406)));
    assert_eq!(s.turn_start_of(903_405).await?, Some(903_404));
    let left: Vec<(i64, String, bool)> = sqlx::query_as(
        "SELECT t.start_request_id, i.kind, i.data ? 'build_again' FROM memory.semantic_items i
           JOIN memory.operator_turns t ON t.id = i.operator_turn_id ORDER BY 1",
    )
    .fetch_all(&s.handle.pool)
    .await?;
    assert_eq!(
        left,
        [(903_401, true), (903_402, true), (903_406, false)].map(|(start, again)| (
            start,
            "turn_prompt".to_string(),
            again
        )),
        "a changed turn's ending goes and its prompt's row waits to be built again"
    );
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_loop_that_goes_on_after_an_abort_ends_with_its_last_request() -> anyhow::Result<()>
{
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (prompt_id, id, prompt) in [
        ("p-1", 903_501, "start"),
        ("p-1", 903_502, ""),
        ("p-1", 903_503, ""),
        ("p-1", 903_504, ""),
    ] {
        s.capture(s.request_of(prompt_id, id, "primary", prompt))
            .await?;
    }
    s.end_turn(903_501, 505).await?;
    s.capture(s.request_of("p-1", 903_506, "primary", ""))
        .await?;
    s.capture(s.request_of("p-1", 903_507, "primary", ""))
        .await?;
    s.typed_as(&[903_503, 903_504, 903_506, 903_507], "p-2")
        .await?;

    let outcome = s.repair().await?;
    assert_eq!((outcome.turns_opened, outcome.turns_shortened), (1, 1));
    assert_eq!(s.end_of(903_501).await?, (903_502, 503, Some(903_503)));
    assert_eq!(
        s.end_of(903_503).await?,
        (903_507, 507 + 30 * 60, None),
        "the turn does not end before its own last request"
    );
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_prompt_of_a_session_still_at_work_waits_for_a_later_run() -> anyhow::Result<()> {
    let Some(s) = Session::begun(Duration::minutes(20)).await? else {
        return Ok(());
    };
    s.capture(s.request_of("p-1", 903_600, "primary", "start"))
        .await?;
    s.end_turn(903_600, 601).await?;
    s.capture(s.request_of("p-2", 903_610, "subagent", "and the header"))
        .await?;

    let waiting = s.repair().await?;
    assert_eq!((waiting.relabelled, waiting.turns_opened), (0, 0));
    assert_eq!(waiting.sessions_waiting.len(), 1);

    s.capture(s.request_of("p-3", 903_620, "primary", "next"))
        .await?;
    assert_eq!(s.repair().await?.turns_opened, 1);
    assert_eq!(s.end_of(903_610).await?, (903_610, 620, Some(903_620)));
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_turn_an_agent_opened_does_not_end_the_typed_prompts_turn() -> anyhow::Result<()> {
    for (goes_on, last_request) in [(true, 903_705), (false, 903_703)] {
        let Some(s) = Session::new().await? else {
            return Ok(());
        };
        for (prompt_id, id, origin, prompt) in [
            ("p-1", 903_701, "primary", "start"),
            ("p-2", 903_703, "subagent", "and the header"),
            ("p-9", 903_704, "primary", "look for the header"),
            ("p-2", 903_705, "primary", ""),
            ("p-3", 903_706, "primary", "thanks"),
        ] {
            if id != 903_705 || goes_on {
                s.capture(s.request_of(prompt_id, id, origin, prompt))
                    .await?;
            }
        }
        sqlx::query(
            "WITH agent AS (
                 UPDATE requests.requests SET claude_code_agent_id = 'a9', turn_origin_id = o.id
                   FROM requests.turn_origins o
                  WHERE o.code = 'subagent' AND requests.id = 903704)
             UPDATE memory.operator_turns SET opened_by = 'agent' WHERE start_request_id = 903704",
        )
        .execute(&s.handle.pool)
        .await?;
        assert_eq!(s.end_of(903_701).await?.2, Some(903_704));

        assert_eq!(s.repair().await?.turns_opened, 1);
        assert_eq!(s.turn_start_of(903_704).await?, Some(903_704));
        assert_eq!(s.turn_start_of(last_request).await?, Some(903_703));
        assert_eq!(s.end_of(903_701).await?, (903_701, 703, Some(903_703)));
        assert_eq!(
            s.end_of(903_703).await?,
            (i64::try_from(last_request)?, 706, Some(903_706)),
            "the session goes on: {goes_on}"
        );
        s.db.cleanup().await?;
    }
    Ok(())
}

#[tokio::test]
async fn repair_loop_requests_that_only_get_a_new_label_move_their_turns_last_request()
-> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (id, origin, prompt) in [
        (903_801, "primary", "start"),
        (903_802, "subagent", ""),
        (903_803, "subagent", ""),
        (903_804, "primary", "next"),
    ] {
        s.capture(s.request_of("p-1", id, origin, prompt)).await?;
    }
    assert_eq!(s.turn_start_of(903_803).await?, Some(903_801));
    assert_eq!(s.end_of(903_801).await?, (903_801, 804, Some(903_804)));

    let outcome = s.repair().await?;
    assert_eq!((outcome.relabelled, outcome.turns_opened), (2, 0));
    assert_eq!(s.end_of(903_801).await?, (903_803, 804, Some(903_804)));
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_turn_dated_after_its_own_end_ends_where_the_prompt_was_typed() -> anyhow::Result<()>
{
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (prompt_id, id, origin, prompt) in [
        ("p-1", 903_901, "primary", "start"),
        ("p-2", 903_903, "subagent", "and the header"),
        ("p-2", 903_904, "primary", ""),
    ] {
        s.capture(s.request_of(prompt_id, id, origin, prompt))
            .await?;
    }
    s.end_turn(903_901, 905).await?;
    sqlx::query(
        "UPDATE memory.operator_turns SET created_at = closed_at + interval '8 days'
          WHERE start_request_id = 903901",
    )
    .execute(&s.handle.pool)
    .await?;

    let outcome = s.repair().await?;
    assert_eq!((outcome.turns_opened, outcome.turns_shortened), (1, 1));
    assert_eq!(s.end_of(903_901).await?, (903_901, 903, Some(903_903)));
    assert_eq!(s.end_of(903_903).await?, (903_904, 905, None));
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_abort_recorded_after_the_prompt_arrived_does_not_end_the_prompts_turn()
-> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    s.capture(s.request_of("p-1", 903_301, "primary", "start"))
        .await?;
    s.end_turn(903_301, 311).await?;
    let mut typed = s.request_of("p-2", 903_310, "subagent", "and the header");
    typed.completed_at = Some(s.start + Duration::seconds(345));
    s.capture(typed).await?;
    s.capture(s.request_of("p-3", 903_390, "primary", "next"))
        .await?;

    assert_eq!(s.repair().await?.turns_opened, 1);
    assert_eq!(s.end_of(903_301).await?, (903_301, 310, Some(903_310)));
    assert_eq!(
        s.end_of(903_310).await?,
        (903_310, 390, Some(903_390)),
        "the prompt's own answer came after the abort was recorded"
    );
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_prompt_aborted_before_the_running_turn_ended_keeps_that_end() -> anyhow::Result<()>
{
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    s.capture(s.request_of("p-1", 903_301, "primary", "start"))
        .await?;
    s.end_turn(903_301, 311).await?;
    let mut typed = s.request_of("p-2", 903_310, "subagent", "and the header");
    typed.status = RequestStatus::Error("aborted".into());
    typed.completed_at = Some(s.start + Duration::seconds(312));
    s.capture(typed).await?;
    s.capture(s.request_of("p-3", 903_390, "primary", "next"))
        .await?;

    assert_eq!(s.repair().await?.turns_opened, 1);
    assert_eq!(
        s.end_of(903_310).await?,
        (903_310, 311, None),
        "an aborted request is over when it was sent, not when its end was recorded"
    );
    s.db.cleanup().await?;
    Ok(())
}
