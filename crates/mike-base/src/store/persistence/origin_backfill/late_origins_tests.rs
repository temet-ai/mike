use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{Evidence, OperatorTurn};
use crate::session_state::Launcher;
use crate::session_state::kind::is_claude_scratch;
use crate::session_state::origin::is_driven_by;
use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::{HeldPolicy, PersistHandle, test_support};

const SCRATCH: &str = "/tmp/claude-1000/s/1/scratchpad";

fn turn() -> OperatorTurn {
    OperatorTurn {
        turn_id: 1,
        session_id: 1,
        created_at: Utc::now(),
        session_uuid: Uuid::new_v4(),
        cwd: Some("/mnt/data/projects/temet/temet-proxy".to_owned()),
        origin_header: None,
        user_agent: Some("claude-cli/2.1.400 (external, cli)".to_owned()),
    }
}

#[test]
fn a_turn_is_a_programs_only_on_evidence_of_its_own() {
    let own = turn();
    assert_eq!(own.evidence(), None, "a person's session stays theirs");
    assert_eq!(own.as_a_programs(&[7]), None);
    let named = own.as_a_programs(&[1]).map(|turn| turn.evidence);
    assert_eq!(named, Some(Evidence::Named));

    let mut job = turn();
    job.origin_header = Some(format!("launcher=mike_job; session={}", job.session_uuid));
    assert_eq!(job.evidence(), Some(Evidence::Header));
    job.session_uuid = Uuid::new_v4();
    assert_eq!(job.evidence(), None, "the header names another session");

    let scratch = OperatorTurn {
        cwd: Some(SCRATCH.to_owned()),
        ..turn()
    };
    assert_eq!(scratch.evidence(), Some(Evidence::ScratchFolder));
}

fn typed(session: Uuid, id: u64, text: &str) -> InterceptedRequest {
    let mut req =
        crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), &session.to_string());
    req.turn_origin = "primary".into();
    req.human_prompt = text.to_owned();
    req.last_user_message = text.to_owned();
    req.request_headers = vec![(
        "user-agent".into(),
        "claude-cli/2.1.400 (external, cli)".into(),
    )];
    req.completed_at = Some(req.created_at);
    req
}

async fn counts(handle: &PersistHandle, session: Uuid) -> anyhow::Result<[i64; 5]> {
    let row: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "WITH own AS (SELECT t.id, t.start_request_id, t.opened_by, t.session_id
                        FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
                       WHERE s.session_uuid = $1)
         SELECT (SELECT count(*) FROM own WHERE opened_by = 'operator'),
                (SELECT count(*) FROM memory.interjections i JOIN own ON own.start_request_id = i.request_id),
                (SELECT count(*) FROM memory.ask_ledger_entries a JOIN own ON own.id = a.operator_turn_id),
                (SELECT count(*) FROM memory.turn_verdicts v JOIN own ON own.id = v.operator_turn_id),
                (SELECT count(*) FROM decisions.labels l JOIN decisions.records r ON r.id = l.record_id
                   JOIN own ON own.start_request_id = r.request_id)",
    )
    .bind(session)
    .fetch_one(handle.pool())
    .await?;
    Ok([row.0, row.1, row.2, row.3, row.4])
}

async fn conclude(handle: &PersistHandle) -> anyhow::Result<()> {
    sqlx::raw_sql(
        "INSERT INTO memory.interjections (session_id, request_id, text)
         SELECT session_id, start_request_id, 'x' FROM memory.operator_turns;
         INSERT INTO memory.ask_ledger_entries (session_id, operator_turn_id, kind, content)
         SELECT session_id, id, 'initial', 'x' FROM memory.operator_turns;
         INSERT INTO memory.turn_verdicts
                (operator_turn_id, session_id, mode, rubric_version, input_builder_version, model, reaction,
                 delivery, confidence, rationale, unmet_ask, evidence_quality, as_of, input_text)
         SELECT id, session_id, 'live', 'r', 'b', 'local/m', 'unclear', 'none', 0.9, '', '', 'absent', now(), ''
           FROM memory.operator_turns;
         WITH r AS (
             INSERT INTO decisions.records
                    (point, mode, question_set, question_set_hash, model_requested, state, questions,
                     request_body, outcome, session_id, operator_turn_id, request_id)
             SELECT 'turn_judge', 'on', 'q', 'h', 'local/m', '{}', '{}', '{}', 'ok', session_id,
                    NULL, start_request_id
               FROM memory.operator_turns RETURNING id)
         INSERT INTO decisions.outcomes (record_id, label, label_source, writer)
         SELECT id, 'right', 'second_answer', 'claude' FROM r;",
    )
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn an_origin_that_becomes_known_late_takes_back_what_was_concluded() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (program, person) = (Uuid::new_v4(), Uuid::new_v4());
    let prompts = [
        typed(program, 1_088_301, "Say the single word: ready"),
        typed(program, 1_088_302, "stop it"),
        typed(person, 1_088_303, "continue"),
    ];
    for prompt in &prompts {
        handle.record_request(prompt, HeldPolicy::WriteNow).await?;
    }
    conclude(&handle).await?;
    sqlx::query(
        "INSERT INTO prompt_kinds.classifications (request_id, session_id, kind_id)
         SELECT t.start_request_id, t.session_id, k.id
           FROM memory.operator_turns t, prompt_kinds.kinds k WHERE k.code = 'operator'
         ON CONFLICT (request_id) DO NOTHING",
    )
    .execute(handle.pool())
    .await?;
    let window = (
        Utc::now() - Duration::days(2),
        Utc::now() + Duration::hours(1),
    );
    assert!(
        handle
            .operator_turns_a_program_typed(window, &[])
            .await?
            .is_empty(),
        "nothing says yet that a program typed them"
    );
    assert_eq!(counts(&handle, program).await?, [2, 2, 2, 2, 2]);

    sqlx::query("UPDATE sessions.sessions SET cwd = $2 WHERE session_uuid = $1")
        .bind(program)
        .bind(SCRATCH)
        .execute(handle.pool())
        .await?;
    let late = handle.operator_turns_a_program_typed(window, &[]).await?;
    assert_eq!(late.len(), 2);
    assert_eq!(handle.take_back_program_turns(&late).await?.len(), 2);
    assert_eq!(counts(&handle, program).await?, [0, 0, 0, 0, 0]);
    assert_eq!(counts(&handle, person).await?, [1, 1, 1, 1, 1]);
    let again = handle.operator_turns_a_program_typed(window, &[]).await?;
    assert!(again.is_empty());

    let given_back = handle.file_as_a_persons_turns(&[late[0].turn_id]).await?;
    assert_eq!(given_back, [late[0].turn_id]);
    assert_eq!(counts(&handle, program).await?[0], 1);
    let kept = handle.operator_turns_a_program_typed(window, &[]).await?;
    assert!(kept.is_empty(), "a person's word stands: {kept:?}");
    let filed = [late[1].turn_id];
    let named = handle
        .operator_turns_a_program_typed(window, &filed)
        .await?;
    assert_eq!(named.len(), 1, "a filed turn can still be named");
    db.cleanup().await
}

#[tokio::test]
async fn the_database_and_the_code_agree_on_which_sessions_a_program_drives() -> anyhow::Result<()>
{
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let folders = [
        SCRATCH,
        "/private/tmp/claude-501/s/6/scratchpad",
        "/home/unit/.claude/.cache/tmp/claude-1000/x/y",
        "/home/dawiddutoit",
        "/tmp/claude-notes/x",
        "/mnt/data/projects/temet/temet-proxy",
    ];
    let (launchers, cwds): (Vec<String>, Vec<String>) = Launcher::ALL
        .iter()
        .flat_map(|launcher| folders.map(|cwd| (launcher.as_str().to_owned(), cwd.to_owned())))
        .unzip();
    let in_sql: Vec<bool> = sqlx::query_scalar(
        "SELECT sessions.is_driven_by_a_program(p.launcher, p.cwd)
           FROM unnest($1::text[], $2::text[]) WITH ORDINALITY AS p(launcher, cwd, nth)
          ORDER BY p.nth",
    )
    .bind(&launchers)
    .bind(&cwds)
    .fetch_all(handle.pool())
    .await?;
    let in_code: Vec<bool> = launchers
        .iter()
        .zip(&cwds)
        .map(|(launcher, cwd)| {
            Launcher::parse(launcher).is_some_and(is_driven_by) || is_claude_scratch(cwd)
        })
        .collect();
    assert_eq!(in_sql, in_code);
    let unknown: bool = sqlx::query_scalar("SELECT sessions.is_driven_by_a_program(NULL, NULL)")
        .fetch_one(handle.pool())
        .await?;
    assert!(!unknown);
    db.cleanup().await
}
