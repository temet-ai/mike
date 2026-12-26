use sqlx::PgPool;

use super::materialize_turn_aggregates;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support as test_util;

const SUGGESTION: &str = "switch it off, local only for now";

async fn shared_handle() -> anyhow::Result<Option<PersistHandle>> {
    let Some(server) = test_util::TestDb::bootstrap().await? else {
        return Ok(None);
    };
    Ok(Some(server.acquire().await?.persist().await?))
}

async fn seed_session(pool: &PgPool) -> anyhow::Result<(i64, i64)> {
    let project = format!("/turn-text/{}", uuid::Uuid::new_v4());
    let project_id = test_util::seed_project(pool, &project).await?;
    let session_id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, NOW(), NOW()) RETURNING id",
    )
    .bind(project_id)
    .fetch_one(pool)
    .await?;
    Ok((project_id, session_id))
}

async fn seed_request(
    pool: &PgPool,
    session_id: i64,
    project_id: i64,
    origin: &str,
    texts: &[&str],
) -> anyhow::Result<i64> {
    let request_id: i64 = sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count,
             is_tool_loop, status_id, params, last_user_message, human_prompt,
             turn_type_id, turn_origin_id, created_at, completed_at)
         SELECT $1, $2, rm.id, '/v1/messages', true, 1, false, rs.id, '{}'::jsonb, '', '',
                rtt.id, rto.id, NOW(), NOW()
           FROM requests.methods rm, requests.statuses rs,
                requests.turn_types rtt, requests.turn_origins rto
          WHERE rm.code = 'POST' AND rs.code = 'complete'
            AND rtt.code = 'user_prompt' AND rto.code = $3
          RETURNING id",
    )
    .bind(session_id)
    .bind(project_id)
    .bind(origin)
    .fetch_one(pool)
    .await?;
    test_util::seed_text_blocks(pool, request_id, texts).await?;
    Ok(request_id)
}

async fn turn_over(
    pool: &PgPool,
    session_id: i64,
    project_id: i64,
    requests: &[i64],
) -> anyhow::Result<i64> {
    let turn_id: i64 = sqlx::query_scalar(
        "INSERT INTO memory.operator_turns
             (session_id, project_id, start_request_id, end_request_id, outcome_id, closed_at)
         SELECT $1, $2, $3, $4, tot.id, NOW() FROM memory.turn_outcomes tot WHERE tot.code = 'unknown'
         RETURNING id",
    )
    .bind(session_id)
    .bind(project_id)
    .bind(requests[0])
    .bind(requests[requests.len() - 1])
    .fetch_one(pool)
    .await?;
    sqlx::query("UPDATE requests.requests SET operator_turn_id = $1 WHERE id = ANY($2)")
        .bind(turn_id)
        .bind(requests)
        .execute(pool)
        .await?;
    Ok(turn_id)
}

async fn materialized_text(handle: &PersistHandle, turn_id: i64) -> anyhow::Result<Option<String>> {
    let mut tx = handle.pool.begin().await?;
    materialize_turn_aggregates(&mut tx, turn_id).await?;
    tx.commit().await?;
    Ok(
        sqlx::query_scalar("SELECT final_assistant_text FROM memory.operator_turns WHERE id = $1")
            .bind(turn_id)
            .fetch_one(&handle.pool)
            .await?,
    )
}

#[tokio::test]
async fn final_text_leaves_out_suggestion_sidecar_text() -> anyhow::Result<()> {
    let Some(handle) = shared_handle().await? else {
        return Ok(());
    };
    let (project_id, session_id) = seed_session(&handle.pool).await?;
    let answer = seed_request(
        &handle.pool,
        session_id,
        project_id,
        "primary",
        &["All done."],
    )
    .await?;
    let suggestion = seed_request(
        &handle.pool,
        session_id,
        project_id,
        "next_input_suggestion_sidecar",
        &[SUGGESTION],
    )
    .await?;
    let turn = turn_over(&handle.pool, session_id, project_id, &[answer, suggestion]).await?;

    let text = materialized_text(&handle, turn).await?;

    assert_eq!(text.as_deref(), Some("All done."));
    Ok(())
}

#[tokio::test]
async fn final_text_is_empty_when_only_a_sidecar_spoke() -> anyhow::Result<()> {
    let Some(handle) = shared_handle().await? else {
        return Ok(());
    };
    let (project_id, session_id) = seed_session(&handle.pool).await?;
    let suggestion = seed_request(
        &handle.pool,
        session_id,
        project_id,
        "next_input_suggestion_sidecar",
        &[SUGGESTION],
    )
    .await?;
    let turn = turn_over(&handle.pool, session_id, project_id, &[suggestion]).await?;

    let text = materialized_text(&handle, turn).await?;

    assert_eq!(text, None);
    Ok(())
}

async fn seed_narrated_turn(handle: &PersistHandle) -> anyhow::Result<i64> {
    let (project_id, session_id) = seed_session(&handle.pool).await?;
    let mut requests = Vec::new();
    for (origin, texts) in [
        ("primary", vec!["I'll read the log first."]),
        ("next_input_suggestion_sidecar", vec![SUGGESTION]),
        (
            "primary",
            vec!["The disk was full.", "\n\n", "I freed 4 GB."],
        ),
        ("monitor_sidecar", vec!["All quiet."]),
    ] {
        requests.push(seed_request(&handle.pool, session_id, project_id, origin, &texts).await?);
    }
    turn_over(&handle.pool, session_id, project_id, &requests).await
}

const NARRATED: &str = "I'll read the log first.\n\nThe disk was full.\n\nI freed 4 GB.";

#[tokio::test]
async fn final_text_of_a_narrated_turn_keeps_its_blocks_apart() -> anyhow::Result<()> {
    let Some(handle) = shared_handle().await? else {
        return Ok(());
    };
    let turn = seed_narrated_turn(&handle).await?;

    let text = materialized_text(&handle, turn).await?;

    assert_eq!(text.as_deref(), Some(NARRATED));
    Ok(())
}

#[tokio::test]
async fn final_text_after_an_inherited_refresh_keeps_its_blocks_apart() -> anyhow::Result<()> {
    let Some(handle) = shared_handle().await? else {
        return Ok(());
    };
    let turn = seed_narrated_turn(&handle).await?;

    sqlx::query("SELECT memory.refresh_inherited_turns($1)")
        .bind(vec![turn])
        .execute(&handle.pool)
        .await?;

    let text: Option<String> =
        sqlx::query_scalar("SELECT final_assistant_text FROM memory.operator_turns WHERE id = $1")
            .bind(turn)
            .fetch_one(&handle.pool)
            .await?;
    assert_eq!(text.as_deref(), Some(NARRATED));
    Ok(())
}

#[tokio::test]
async fn text_view_of_an_open_turn_reads_as_it_will_be_stored() -> anyhow::Result<()> {
    let Some(handle) = shared_handle().await? else {
        return Ok(());
    };
    let turn = seed_narrated_turn(&handle).await?;
    sqlx::query("UPDATE memory.operator_turns SET closed_at = NULL WHERE id = $1")
        .bind(turn)
        .execute(&handle.pool)
        .await?;

    let text: Option<String> = sqlx::query_scalar(
        "SELECT final_assistant_text FROM mike.operator_turn_text_v WHERE turn_id = $1",
    )
    .bind(turn)
    .fetch_one(&handle.pool)
    .await?;

    assert_eq!(text.as_deref(), Some(NARRATED));
    Ok(())
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Closing {
    answer: Option<String>,
    missing: Option<String>,
    last_words: Option<String>,
}

impl Closing {
    fn answered(answer: &str) -> Self {
        Self {
            answer: Some(answer.to_owned()),
            missing: None,
            last_words: None,
        }
    }

    fn without(missing: &str, last_words: Option<&str>) -> Self {
        Self {
            answer: None,
            missing: Some(missing.to_owned()),
            last_words: last_words.map(str::to_owned),
        }
    }
}

struct Turns {
    handle: PersistHandle,
    project_id: i64,
    session_id: i64,
}

type Said<'a> = (&'a str, &'a [&'a str], Option<&'a str>);

impl Turns {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(handle) = shared_handle().await? else {
            return Ok(None);
        };
        let (project_id, session_id) = seed_session(&handle.pool).await?;
        Ok(Some(Self {
            handle,
            project_id,
            session_id,
        }))
    }

    async fn turn(&self, requests: &[Said<'_>]) -> anyhow::Result<(i64, Vec<i64>)> {
        let pool = &self.handle.pool;
        let mut ids = Vec::new();
        for (origin, texts, stop) in requests {
            let id = seed_request(pool, self.session_id, self.project_id, origin, texts).await?;
            if let Some(reason) = stop {
                test_util::seed_stop(pool, id, reason).await?;
            }
            ids.push(id);
        }
        let turn = turn_over(pool, self.session_id, self.project_id, &ids).await?;
        sqlx::query("UPDATE memory.operator_turns SET final_assistant_text = 'x' WHERE id = $1")
            .bind(turn)
            .execute(pool)
            .await?;
        Ok((turn, ids))
    }

    async fn closing(&self, turn: i64) -> anyhow::Result<Closing> {
        Ok(
            sqlx::query_as("SELECT answer, missing, last_words FROM memory.turn_closings($1)")
                .bind(vec![turn])
                .fetch_one(&self.handle.pool)
                .await?,
        )
    }
}

#[tokio::test]
async fn the_final_answer_is_what_the_last_main_request_said_when_it_stopped() -> anyhow::Result<()>
{
    let Some(t) = Turns::new().await? else {
        return Ok(());
    };
    let (turn, _) = t
        .turn(&[
            ("primary", &["I look first."], Some("tool_use")),
            (
                "primary",
                &["It works.", "Two files changed."],
                Some("end_turn"),
            ),
            ("monitor_sidecar", &["All quiet."], Some("end_turn")),
            ("subagent", &["I found three callers."], Some("end_turn")),
        ])
        .await?;
    let answer = "It works.\n\nTwo files changed.";
    assert_eq!(t.closing(turn).await?, Closing::answered(answer));
    let answers = t.handle.turn_answers(&[turn]).await?;
    assert_eq!(answers.get(&turn).map(String::as_str), Some(answer));
    assert!(t.handle.turn_answers(&[]).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn nothing_stands_in_for_a_final_answer_that_is_not_there() -> anyhow::Result<()> {
    let Some(t) = Turns::new().await? else {
        return Ok(());
    };
    let cases: [(&[Said<'_>], Closing); 5] = [
        (
            &[
                ("primary", &["Now I run it."], Some("tool_use")),
                ("primary", &[], Some("tool_use")),
            ],
            Closing::without("still_working", Some("Now I run it.")),
        ),
        (
            &[
                ("primary", &["Done."], Some("end_turn")),
                ("primary", &["One more th"], None),
            ],
            Closing::without("cut_off", Some("One more th")),
        ),
        (
            &[
                ("primary", &[], Some("tool_use")),
                ("subagent", &["I found three callers."], Some("end_turn")),
            ],
            Closing::without("still_working", None),
        ),
        (
            &[("primary", &[], Some("end_turn"))],
            Closing::without("said_nothing", None),
        ),
        (
            &[("monitor_sidecar", &["All quiet."], Some("end_turn"))],
            Closing::without("no_request", None),
        ),
    ];
    for (requests, wanted) in cases {
        let (turn, _) = t.turn(requests).await?;
        assert_eq!(t.closing(turn).await?, wanted, "{requests:?}");
        assert!(t.handle.turn_answers(&[turn]).await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn a_recap_and_a_request_an_agent_made_are_not_the_sessions_answer() -> anyhow::Result<()> {
    let Some(t) = Turns::new().await? else {
        return Ok(());
    };
    let said: Said<'_> = ("primary", &["Fixed."], Some("end_turn"));
    let other: Said<'_> = ("primary", &["You were fixing a test."], Some("end_turn"));
    let (recapped, requests) = t.turn(&[said, other]).await?;
    sqlx::query(
        "INSERT INTO prompt_kinds.classifications (request_id, session_id, kind_id)
         SELECT $1, $2, k.id FROM prompt_kinds.kinds k WHERE k.code = 'session-recap'",
    )
    .bind(requests[1])
    .bind(t.session_id)
    .execute(&t.handle.pool)
    .await?;
    let (by_an_agent, requests) = t.turn(&[said, other]).await?;
    sqlx::query("UPDATE requests.requests SET claude_code_agent_id = 'a1' WHERE id = $1")
        .bind(requests[1])
        .execute(&t.handle.pool)
        .await?;
    for turn in [recapped, by_an_agent] {
        assert_eq!(t.closing(turn).await?, Closing::answered("Fixed."));
    }
    Ok(())
}

async fn facts_built_through(pool: &PgPool, turn: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT max_request_id FROM memory.turn_facts WHERE operator_turn_id = $1",
    )
    .bind(turn)
    .fetch_one(pool)
    .await?)
}

async fn build_facts(pool: &PgPool, turn: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version)
         SELECT id, session_id, 'test', now(), end_request_id, 'genuine', 'genuine',
                'none_session_settled', 'none_session_settled',
                0, 0, false, false, 'next_prompt', 'none', 'test'
           FROM memory.operator_turns WHERE id = $1
         ON CONFLICT (operator_turn_id) DO UPDATE SET max_request_id = EXCLUDED.max_request_id",
    )
    .bind(turn)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn facts_are_built_again_only_when_the_text_they_measure_changed() -> anyhow::Result<()> {
    let Some(handle) = shared_handle().await? else {
        return Ok(());
    };
    let turn = seed_narrated_turn(&handle).await?;
    build_facts(&handle.pool, turn).await?;

    materialized_text(&handle, turn).await?;
    assert_eq!(facts_built_through(&handle.pool, turn).await?, 0);

    build_facts(&handle.pool, turn).await?;
    materialized_text(&handle, turn).await?;
    let refresh = "SELECT memory.refresh_inherited_turns($1)";
    sqlx::query(refresh)
        .bind(vec![turn])
        .execute(&handle.pool)
        .await?;
    assert!(facts_built_through(&handle.pool, turn).await? > 0);

    sqlx::query("UPDATE memory.operator_turns SET final_assistant_text = 'x' WHERE id = $1")
        .bind(turn)
        .execute(&handle.pool)
        .await?;
    sqlx::query(refresh)
        .bind(vec![turn])
        .execute(&handle.pool)
        .await?;
    assert_eq!(facts_built_through(&handle.pool, turn).await?, 0);
    Ok(())
}
