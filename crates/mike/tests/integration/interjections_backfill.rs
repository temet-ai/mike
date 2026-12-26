use chrono::{DateTime, Duration, Utc};
use mike::llm::OpenRouterClient;
use mike::llm::decisions::point::Decider;
use mike::llm::decisions::record::DecisionMode;
use mike::settings::SettingsOverlay;
use mike::steerer::correction_classifier::POINT;
use mike::steerer::fleet::interjection_backfill::{self, Tally};
use mike::store::persistence::PersistHandle;
use mike::store::test_support::{self, TestDb};
use serde_json::json;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

const PROMPTS: [(&str, &str); 5] = [
    ("launcher", "TemeT: review the pull request."),
    ("operator", "why are you rerunning the tests"),
    ("machine", "<task-notification>done</task-notification>"),
    ("operator", "<task-notification>done</task-notification>"),
    ("operator", "just ship it"),
];

async fn session(
    db: &PersistHandle,
    project: i64,
    launcher: &str,
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, launcher,
                                        launcher_rule, launched_for)
         VALUES (gen_random_uuid(), $1, $2, $2, $3, 'temet_cwd', '{\"role\": \"reviewer\"}')
         RETURNING id",
    )
    .bind(project)
    .bind(at)
    .bind(launcher)
    .fetch_one(db.pool())
    .await?;
    for (minute, (opened_by, text)) in (0..).zip(PROMPTS) {
        sqlx::query(
            "WITH asked AS (
                 INSERT INTO requests.requests (
                     session_id, project_id, method_id, path, is_streaming, message_count,
                     is_tool_loop, status_id, params, last_user_message, human_prompt,
                     turn_type_id, turn_origin_id, created_at, completed_at)
                 SELECT $1, $2, rm.id, '/v1/messages', true, 1, false, rs.id, '{}', $3, $3,
                        rtt.id, rto.id, $5, $5
                   FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                        requests.turn_origins rto
                  WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
                    AND rto.code = 'primary'
                 RETURNING id)
             INSERT INTO memory.operator_turns
                    (session_id, project_id, start_request_id, end_request_id, outcome_id,
                     classified_at, opened_by, user_prompt, created_at, closed_at)
             SELECT $1, $2, asked.id, asked.id, o.id, now(), $4, $3, $5, now()
               FROM asked, memory.turn_outcomes o WHERE o.code = 'unknown'",
        )
        .bind(session)
        .bind(project)
        .bind(text)
        .bind(opened_by)
        .bind(at + Duration::minutes(minute))
        .execute(db.pool())
        .await?;
    }
    Ok(())
}

type Row = (String, Option<String>, DateTime<Utc>);

async fn rows(db: &PersistHandle) -> anyhow::Result<Vec<Row>> {
    Ok(sqlx::query_as(
        "SELECT text, kind, created_at FROM memory.interjections ORDER BY request_id",
    )
    .fetch_all(db.pool())
    .await?)
}

#[tokio::test]
async fn interjections_backfill_counts_in_a_dry_run_and_classifies_once_on_execute()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping interjections_backfill test");
        return Ok(());
    };
    let handle = test_db.acquire_isolated().await?;
    let db = handle.persist().await?;
    let from = DateTime::parse_from_rfc3339("2026-12-02T00:00:00Z")?.with_timezone(&Utc);
    let project = test_support::seed_project(db.pool(), "interjections-backfill").await?;
    session(&db, project, "temet_work", from + Duration::hours(1)).await?;
    session(&db, project, "temet_work", from - Duration::days(1)).await?;
    session(&db, project, "person", from + Duration::hours(1)).await?;

    let dry = interjection_backfill::run(&db, from, None).await?;
    assert_eq!(
        dry,
        Tally {
            found: 2,
            ..Tally::default()
        }
    );
    assert_eq!(rows(&db).await?, vec![]);

    let jev = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "jev", "model": "test/jev",
            "answers": {
                "corrects_prior_turn": {"type": "noul", "noul": 0.2},
                "interjection_kind": {"type": "choice", "choice": "push_to_finish",
                                      "probabilities": {"push_to_finish": 0.9}}
            },
            "usage": {"input_tokens": 1, "output_tokens": 1, "cost": 0.0001}
        })))
        .expect(2)
        .mount(&jev)
        .await;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "test/model".to_owned(),
        Some(jev.uri()),
        None,
    )?;
    let overlay = SettingsOverlay::default();
    let decider = Decider::with_mode(&client, &db, &overlay, POINT, DecisionMode::On)
        .ok_or_else(|| anyhow::anyhow!("no decider"))?;
    let done = interjection_backfill::run(&db, from, Some(&decider)).await?;
    let both = Tally {
        found: 2,
        recorded: 2,
        classified: 2,
        ..Tally::default()
    };
    assert_eq!(done, both);
    let kind = Some("push_to_finish".to_owned());
    let expected = vec![
        (
            "why are you rerunning the tests".to_owned(),
            kind.clone(),
            from + Duration::minutes(61),
        ),
        (
            "just ship it".to_owned(),
            kind,
            from + Duration::minutes(64),
        ),
    ];
    assert_eq!(rows(&db).await?, expected);

    let again = interjection_backfill::run(&db, from, Some(&decider)).await?;
    assert_eq!(again, Tally::default());
    assert_eq!(rows(&db).await?, expected);
    handle.cleanup().await
}
