use chrono::{Duration, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::improvement::repeats::AskKind;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_session_turns,
};

struct Said<'a> {
    words: &'a str,
    after: &'a str,
    session_kind: &'a str,
}

fn typed<'a>(words: &'a str, after: &'a str) -> Said<'a> {
    Said {
        words,
        after,
        session_kind: "interactive",
    }
}

async fn seed(pool: &PgPool, project: i64, said: &Said<'_>) -> anyhow::Result<()> {
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind)
         VALUES ($1, $2, now(), now(), $3)",
    )
    .bind(session)
    .bind(project)
    .bind(said.session_kind)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &session.to_string(), project, 2).await?;
    sqlx::query(
        "WITH turns AS (
             SELECT t.id, row_number() OVER (ORDER BY t.id) = 2 AS is_last
               FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
              WHERE s.session_uuid = $1),
         said AS (
             UPDATE memory.operator_turns t
                SET opened_by = 'operator', subject_agent = 'chart-drawer',
                    user_prompt = CASE WHEN is_last THEN $2 ELSE 'draw the ferry map' END,
                    final_assistant_text = CASE WHEN is_last THEN 'Done.' ELSE $3 END
               FROM turns WHERE turns.id = t.id
          RETURNING t.id, t.session_id)
         INSERT INTO memory.turn_facts (
             operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
             ended_on_version)
         SELECT id, session_id, 'v', now(), 1, 'genuine', 'genuine', 'pending', 'pending',
                0, 0, false, false, 'next_prompt', 'none', 'v'
           FROM said",
    )
    .bind(session)
    .bind(said.words)
    .bind(said.after)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn sieved_prompts_are_the_four_kinds_the_operator_typed_and_no_other() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/srv/repeats-sieve").await?;
    let asked_for_a_go = "The map is drawn. Shall I publish it?";
    let long = format!("{}{asked_for_a_go}", "a quay and a crane ".repeat(30));
    let cut = &long[long.len() - 420..];
    let end_of_long = format!("…{}", cut.trim_start_matches(|c| c != ' ').trim_start());
    let mut all = vec![
        typed("the whole laptop lags while the tests run", "Done."),
        typed("so, where are we?", "Done."),
        typed("ok, do it", asked_for_a_go),
        typed("ok, do it", "The map is drawn."),
        typed("yes please", &long),
        typed("I already said that the legend goes on the left", "Done."),
        typed("where do we stand with the tide table", "Done."),
        typed("my disk is full", "Done."),
        typed("yes, go ahead and publish it", asked_for_a_go),
        typed("like I said, the legend goes on the left", "Done."),
        typed("try again", "Done."),
        typed("put a legend beside the map please", "Done."),
        typed(
            "The user sent a new message while you were working:\nstatus?",
            "Done.",
        ),
    ];
    all.push(Said {
        session_kind: "print",
        ..typed("any news?", "Done.")
    });
    for said in &all {
        seed(persist.pool(), project, said).await?;
    }

    let since = Utc::now() - Duration::days(1);
    let mut found: Vec<(String, Option<AskKind>, Option<String>)> = persist
        .eval()
        .list_sieved_prompts(since)
        .await?
        .into_iter()
        .map(|p| (p.text, p.kind, p.said_before))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    db.cleanup().await?;

    let expected = [
        (
            "I already said that the legend goes on the left",
            AskKind::Again,
            None,
        ),
        (
            "like I said, the legend goes on the left",
            AskKind::Again,
            None,
        ),
        ("my disk is full", AskKind::SlowMachine, None),
        ("ok, do it", AskKind::Go, Some(asked_for_a_go)),
        ("so, where are we?", AskKind::Status, None),
        ("status?", AskKind::Status, None),
        (
            "the whole laptop lags while the tests run",
            AskKind::SlowMachine,
            None,
        ),
        (
            "where do we stand with the tide table",
            AskKind::Status,
            None,
        ),
        ("yes please", AskKind::Go, Some(end_of_long.as_str())),
        (
            "yes, go ahead and publish it",
            AskKind::Go,
            Some(asked_for_a_go),
        ),
    ];
    assert_eq!(
        found,
        expected.map(|(text, kind, before)| (
            text.to_owned(),
            Some(kind),
            before.map(str::to_owned)
        ))
    );
    Ok(())
}
