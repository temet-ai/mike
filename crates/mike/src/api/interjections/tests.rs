use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};

use super::{ListQuery, WeeklyQuery, instant, list_interjections, weekly_interjections};
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

async fn body(answer: Response) -> anyhow::Result<Value> {
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

async fn seed(persist: &PersistHandle) -> anyhow::Result<()> {
    let project = seed_project(persist.pool(), "/srv/interjections-api").await?;
    sqlx::query(
        "WITH said(launcher, launched_for, at, kind, words) AS (VALUES
             ('temet_work', '{\"issue\": \"temet-ai/mike#629\", \"stage\": \"review\", \"role\": \"reviewer\"}'::jsonb,
              '2026-12-02T10:00:00Z'::timestamptz, 'stage_correction', 'do not rerun the tests'),
             ('temet_herdr', '{\"issue\": \"mike#630\", \"stage\": \"plan-review\"}'::jsonb,
              '2026-12-03T10:00:00Z'::timestamptz, 'progress', 'why so long'),
             ('temet_work', '{\"issue\": \"temet-ai/mike#631\", \"role\": \"builder\"}'::jsonb,
              '2026-12-08T10:00:00Z'::timestamptz, NULL, 'ship it')),
         sessions AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, launcher,
                                            launcher_rule, launched_for)
             SELECT gen_random_uuid(), $1, at, at, launcher, 'temet_cwd', launched_for FROM said
             RETURNING id, first_seen),
         asked AS (
             INSERT INTO requests.requests (session_id, project_id, method_id, path, is_streaming,
                                            message_count, is_tool_loop, status_id, params,
                                            last_user_message, human_prompt, turn_type_id,
                                            turn_origin_id, created_at)
             SELECT s.id, $1, m.id, '/v1/messages', true, 1, false, rs.id, '{}', '', '', tt.id,
                    o.id, s.first_seen
               FROM sessions s, requests.methods m, requests.statuses rs, requests.turn_types tt,
                    requests.turn_origins o
              WHERE m.code = 'POST' AND rs.code = 'complete' AND tt.code = 'user_prompt'
                AND o.code = 'primary'
             RETURNING id, session_id, created_at)
         INSERT INTO memory.interjections (session_id, request_id, text, kind, probability, created_at,
                                           classified_at)
         SELECT asked.session_id, asked.id, said.words, said.kind,
                CASE WHEN said.kind IS NOT NULL THEN 0.75 END, said.at,
                CASE WHEN said.kind IS NOT NULL THEN said.at END
           FROM asked JOIN said ON said.at = asked.created_at",
    )
    .bind(project)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn words(state: &AppState, query: ListQuery) -> anyhow::Result<Vec<String>> {
    let answer = body(list_interjections(State(state.clone()), Query(query)).await).await?;
    let rows = answer["interjections"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("no rows in {answer}"))?;
    Ok(rows
        .iter()
        .filter_map(|row| row["text"].as_str().map(str::to_owned))
        .collect())
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn since_takes_a_day_or_a_time_and_names_what_it_refuses() -> anyhow::Result<()> {
    let day = instant("since", Some("2026-12-01")).map_err(anyhow::Error::msg)?;
    let time = instant("since", Some("2026-12-01T01:00:00+01:00")).map_err(anyhow::Error::msg)?;
    assert_eq!(day, time);
    assert_eq!(instant("since", None), Ok(None));
    let refused = instant("until", Some("last week"))
        .err()
        .unwrap_or_default();
    assert!(refused.contains("until `last week`"), "{refused}");
    Ok(())
}

#[tokio::test]
async fn an_unknown_launcher_or_kind_is_400() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let person = ListQuery {
        launcher: some("person"),
        ..ListQuery::default()
    };
    let kind = ListQuery {
        kind: some("angry"),
        ..ListQuery::default()
    };
    for query in [person, kind] {
        let answer = list_interjections(State(state.clone()), Query(query)).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    }
    let weekly = WeeklyQuery {
        since: some("12/2026"),
        ..WeeklyQuery::default()
    };
    let answer = weekly_interjections(State(state), Query(weekly)).await;
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    Ok(())
}

fn filter_cases() -> Vec<(ListQuery, Vec<&'static str>)> {
    let none = ListQuery::default;
    vec![
        (
            none(),
            vec!["ship it", "why so long", "do not rerun the tests"],
        ),
        (
            ListQuery {
                since: some("2026-12-03"),
                until: some("2026-12-08"),
                ..none()
            },
            vec!["why so long"],
        ),
        (
            ListQuery {
                launcher: some("temet_work"),
                ..none()
            },
            vec!["ship it", "do not rerun the tests"],
        ),
        (
            ListQuery {
                issue: some("mike#629"),
                ..none()
            },
            vec!["do not rerun the tests"],
        ),
        (
            ListQuery {
                issue: some("temet-ai/mike#630"),
                ..none()
            },
            vec!["why so long"],
        ),
        (
            ListQuery {
                stage: some("plan-review"),
                ..none()
            },
            vec!["why so long"],
        ),
        (
            ListQuery {
                role: some("builder"),
                ..none()
            },
            vec!["ship it"],
        ),
        (
            ListQuery {
                kind: some("stage_correction"),
                ..none()
            },
            vec!["do not rerun the tests"],
        ),
        (
            ListQuery {
                kind: some("unclassified"),
                ..none()
            },
            vec!["ship it"],
        ),
    ]
}

#[tokio::test]
async fn interjections_are_listed_by_filter_and_counted_by_week() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    seed(&handle).await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle);

    for (query, expected) in filter_cases() {
        let asked = format!("{query:?}");
        assert_eq!(words(&state, query).await?, expected, "{asked}");
    }

    let page = ListQuery {
        limit: Some(1),
        offset: Some(2),
        ..ListQuery::default()
    };
    let last = body(list_interjections(State(state.clone()), Query(page)).await).await?;
    assert_eq!(
        (&last["has_more"], &last["next_offset"]),
        (&json!(false), &Value::Null)
    );
    let row = &last["interjections"][0];
    assert_eq!(row["launcher"], "temet_work");
    assert_eq!(row["launched_for"]["role"], "reviewer");
    assert_eq!(row["kind"], "stage_correction");
    assert_eq!(row["probability"], 0.75);
    assert!(row["session_id"].is_string() && row["request_id"].is_i64());
    let first = ListQuery {
        limit: Some(1),
        ..ListQuery::default()
    };
    let first = body(list_interjections(State(state.clone()), Query(first)).await).await?;
    assert_eq!(
        (&first["has_more"], &first["next_offset"]),
        (&json!(true), &json!(1))
    );

    let weekly = WeeklyQuery {
        since: some("2026-12-01"),
        ..WeeklyQuery::default()
    };
    let weekly = body(weekly_interjections(State(state), Query(weekly)).await).await?;
    let week = |week: &str, launcher: &str, stage: &str, kind: &str| json!({"week": week, "launcher": launcher, "stage": stage, "kind": kind, "count": 1, "sessions": 1});
    assert_eq!(
        weekly["weeks"],
        json!([
            week("2026-12-07", "temet_work", "builder", "unclassified"),
            week("2026-11-30", "temet_herdr", "plan-review", "progress"),
            week("2026-11-30", "temet_work", "reviewer", "stage_correction"),
        ])
    );
    db.cleanup().await
}
