use serde_json::{Value, json};

use crate::llm::decisions::outcome_sync_support_tests::{Env, pair};

const SHA: &str = "7a88af4598e09e14c5189c7b69977aa64b1145ac";

type Pick = (Option<i64>, f64);
type Case<'a> = (&'a [&'a str], &'a [Pick], Option<&'a str>);

async fn other_session(env: &Env) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM sessions.sessions WHERE project_id = $1 AND id <> $2 ORDER BY id LIMIT 1",
    )
    .bind(env.project)
    .bind(env.session_id)
    .fetch_one(env.handle.pool())
    .await?)
}

async fn commit(env: &Env, session: i64, path: &str, minutes: i32) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO workspace.change_events
             (project_id, checkout, at, kind, session_id, paths, subject, detail)
         VALUES ($1, '/tmp/authors', now() + ($2::int * interval '1 minute'), 'commit', $3,
                 ARRAY[$4], 'a commit', $5)",
    )
    .bind(env.project)
    .bind(minutes)
    .bind(session)
    .bind(path)
    .bind(json!({"sha": SHA, "author": "shell", "named_by_tool_use_id": 1}))
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

struct Asked<'a> {
    files: &'a [&'a str],
    candidates: [i64; 2],
    picks: &'a [Pick],
}

async fn asked(env: &Env, asked: Asked<'_>) -> anyhow::Result<i64> {
    let sessions: Vec<Value> = asked
        .candidates
        .iter()
        .map(|session| json!({"id": format!("s{session}")}))
        .collect();
    let state = match asked.files {
        [one] => json!({"changed_file": one, "candidate_sessions": sessions}),
        several => json!({"changed_files": several, "candidate_sessions": sessions}),
    };
    let answers: serde_json::Map<String, Value> = asked
        .picks
        .iter()
        .enumerate()
        .map(|(at, (session, share))| {
            let key = if at == 0 {
                "who".to_owned()
            } else {
                format!("who_{}", at + 1)
            };
            let picked = session.map_or("unknown".to_owned(), |s| format!("s{s}"));
            let answer = json!({
                "type": "choice", "choice": &picked, "probabilities": {&picked: share}
            });
            (key, answer)
        })
        .collect();
    Ok(sqlx::query_scalar(
        "INSERT INTO decisions.records
             (created_at, point, mode, question_set, question_set_hash, model_requested, state,
              questions, request_body, outcome, answers, thresholds)
         VALUES (now() - interval '60 minutes', 'change_author', 'on', 'test_v1', 'h', 'local/m',
                 $1, '{}'::jsonb, '{}'::jsonb, 'ok', $2, '{\"pick_at\": 0.5}'::jsonb)
         RETURNING id",
    )
    .bind(state)
    .bind(Value::Object(answers))
    .fetch_one(env.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_commit_soon_after_a_change_labels_the_answers_that_named_a_session() -> anyhow::Result<()>
{
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let (me, other) = (env.session_id, other_session(&env).await?);
    commit(&env, me, "src/mine.rs", -50).await?;
    commit(&env, me, "src/late.rs", -40).await?;
    commit(&env, me, "src/both.rs", -55).await?;
    commit(&env, other, "src/both.rs", -50).await?;
    let mine: &[&str] = &["src/mine.rs"];
    let cases: [Case<'_>; 7] = [
        (mine, &[(Some(me), 0.9)], Some("right")),
        (mine, &[(Some(other), 0.9)], Some("wrong")),
        (mine, &[(Some(me), 0.4)], None),
        (mine, &[(None, 0.9)], None),
        (&["src/late.rs"], &[(Some(me), 0.9)], None),
        (&["src/both.rs"], &[(Some(me), 0.9)], None),
        (
            &["src/unseen.rs", "src/mine.rs"],
            &[(Some(other), 0.9), (Some(me), 0.9)],
            Some("right"),
        ),
    ];
    let mut expected = Vec::new();
    for (files, picks, label) in cases {
        let case = Asked {
            files,
            candidates: [me, other],
            picks,
        };
        expected.push((asked(&env, case).await?, label));
    }
    env.sync().await?;
    for (record, label) in expected {
        let labels: Vec<_> = label
            .into_iter()
            .map(|l| pair(l, "committed_soon_after"))
            .collect();
        assert_eq!(env.labels(record).await?, labels, "{record}");
    }
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}

#[tokio::test]
async fn a_committer_who_was_no_candidate_gives_no_label() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let (me, other) = (env.session_id, other_session(&env).await?);
    commit(&env, me, "src/mine.rs", -50).await?;
    let record = asked(
        &env,
        Asked {
            files: &["src/mine.rs"],
            candidates: [other, other + 1_000],
            picks: &[(Some(other), 0.9)],
        },
    )
    .await?;
    env.sync().await?;
    assert_eq!(env.labels(record).await?, vec![]);
    env.finish().await
}
