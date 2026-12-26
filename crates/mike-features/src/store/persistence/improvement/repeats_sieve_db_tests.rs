use std::collections::HashMap;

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

async fn closing_answers(pool: &PgPool, answers: &[i64]) -> anyhow::Result<HashMap<i64, String>> {
    Ok(sqlx::query_as::<_, (i64, String)>(
        "SELECT id, final_assistant_text FROM memory.operator_turns WHERE id = ANY($1)",
    )
    .bind(answers)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect())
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
    let sieved = persist.eval().list_sieved_prompts(since).await?;
    let answers: Vec<i64> = sieved.iter().filter_map(|p| p.answers_turn).collect();
    let ended = closing_answers(persist.pool(), &answers).await?;
    for prompt in &sieved {
        let of_that_turn = prompt.answers_turn.and_then(|id| ended.get(&id));
        let is_its_end = |shown: &str| {
            of_that_turn.is_some_and(|said| said.ends_with(shown.trim_start_matches('…')))
        };
        assert_eq!(
            prompt.answers_turn.is_some(),
            prompt.kind == Some(AskKind::Go)
        );
        assert!(prompt.said_before.as_deref().is_none_or(is_its_end));
    }
    let mut found: Vec<(String, Option<AskKind>, Option<String>)> = sieved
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

async fn leave_out(pool: &PgPool, words: &str, scope: &str) -> anyhow::Result<()> {
    let left_out = sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('left out ' || gen_random_uuid(), '{}', '{}', 'test') RETURNING id),
         said AS (
             SELECT t.id, t.session_id,
                    (SELECT max(b.id) FROM memory.operator_turns b
                      WHERE b.session_id = t.session_id AND b.id < t.id) AS before
               FROM memory.operator_turns t WHERE t.user_prompt = $1)
         INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT said.session_id,
                CASE $2 WHEN 'turn' THEN said.id WHEN 'turn before' THEN said.before END,
                'scratch_project', batch.id
           FROM said CROSS JOIN batch",
    )
    .bind(words)
    .bind(scope)
    .execute(pool)
    .await?;
    anyhow::ensure!(left_out.rows_affected() == 1, "{words}");
    Ok(())
}

#[tokio::test]
async fn what_was_left_out_is_not_sieved_nor_shown_as_what_a_go_ahead_answers() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/srv/repeats-left-out").await?;
    let asked = "The map is drawn. Shall I publish it?";
    let all = [
        typed("so, where are we?", "Done."),
        typed("where do we stand with the tide table", "Done."),
        typed("my disk is full", "Done."),
        typed("ok, do it", asked),
        typed("yes please", asked),
    ];
    for said in &all {
        seed(persist.pool(), project, said).await?;
    }
    leave_out(persist.pool(), "so, where are we?", "turn").await?;
    leave_out(persist.pool(), "my disk is full", "session").await?;
    leave_out(persist.pool(), "ok, do it", "turn before").await?;

    let since = Utc::now() - Duration::days(1);
    let mut left: Vec<String> = persist
        .eval()
        .list_sieved_prompts(since)
        .await?
        .into_iter()
        .map(|p| p.text)
        .collect();
    left.sort();
    db.cleanup().await?;
    assert_eq!(
        left,
        ["where do we stand with the tide table", "yes please"]
    );
    Ok(())
}
