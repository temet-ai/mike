use crate::llm::decisions::outcome_sync_support_tests::Env;

const RECORDS: i64 = 3000;
const CHOSEN_EVERY: i64 = 40;
const EVENTS: i64 = 3000;
const COMMIT_EVERY: i64 = 30;

async fn seed_unchosen_majority(env: &Env) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (created_at, point, mode, question_set, question_set_hash, model_requested,
              state, questions, request_body, outcome, applied, answers)
         SELECT now() - g * interval '20 seconds', 'change_author', 'on', 'test_v1', 'h',
                'typesafe/jev-1.14',
                jsonb_build_object('changed_file', 'f' || g || '.rs',
                                   'candidate_sessions', jsonb_build_array(jsonb_build_object('id', 's' || $1::bigint))),
                '{}'::jsonb, '{}'::jsonb, 'ok',
                CASE WHEN g % $3 = 0 THEN 'chosen' ELSE 'none' END,
                jsonb_build_object('who', jsonb_build_object('type', 'choice', 'choice', 's' || $1::bigint))
           FROM generate_series(1, $2::bigint) g",
    )
    .bind(env.session_id)
    .bind(RECORDS)
    .bind(CHOSEN_EVERY)
    .execute(env.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO workspace.change_events
             (project_id, checkout, at, kind, session_id, paths, subject, detail)
         SELECT $1, '/tmp/outcomes-plan', now() - g * interval '20 seconds',
                CASE WHEN g % $4 = 0 THEN 'commit' ELSE 'shell_change' END,
                $2, ARRAY['f' || g || '.rs'], 'plan', '{\"author\": \"shell\"}'::jsonb
           FROM generate_series(1, $3::bigint) g",
    )
    .bind(env.project)
    .bind(env.session_id)
    .bind(EVENTS)
    .bind(COMMIT_EVERY)
    .execute(env.handle.pool())
    .await?;
    sqlx::query("ANALYZE decisions.records, workspace.change_events")
        .execute(env.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn change_author_labeller_reads_only_chosen_records_and_commits() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    seed_unchosen_majority(&env).await?;
    let explain = concat!(
        "EXPLAIN (COSTS OFF) ",
        include_str!("sql/outcomes/change_author_next_commit.sql")
    );
    let plan = sqlx::query_scalar::<_, String>(explain)
        .fetch_all(env.handle.pool())
        .await?
        .join("\n");
    assert!(
        plan.contains("idx_decision_records_chosen_point_created"),
        "{plan}"
    );
    assert!(
        plan.contains("idx_change_events_commit_session_at"),
        "{plan}"
    );
    env.finish().await
}
