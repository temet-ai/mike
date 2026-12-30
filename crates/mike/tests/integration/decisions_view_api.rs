use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::test_db::TestDb;

use mike::api::manifest::inspect_router;
use mike::config::ProxyConfig;
use mike::feature_toggles::FeatureToggles;
use mike::state::AppState;
use mike::store::persistence::PersistHandle;

const HOST: &str = "127.0.0.1:9989";
const PAGE: &str = "http://127.0.0.1:9989";
const FACT: &str = "snippet-of-a-session";
const QUESTION: &str = "snippet-of-a-question";
const FAILURE: &str = "snippet-in-a-model-error";
const REMEDY: &str = "snippet-in-a-remedy";
const TOPIC: &str = "a_private_topic";
const COMPUTER: &str = "a-private-laptop.local";

struct Env {
    db: mike::store::test_support::TestDbHandle,
    pool: PgPool,
    router: Router,
    shutdown: CancellationToken,
}

impl Env {
    async fn boot() -> anyhow::Result<Option<Self>> {
        Self::boot_on(|persist| persist).await
    }

    async fn boot_on(place: fn(PersistHandle) -> PersistHandle) -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = factory.acquire_isolated().await?;
        let config = ProxyConfig::try_parse_from([
            "mike",
            "--upstream-url",
            "https://api.anthropic.com",
            "--proxy-listen-addr",
            "127.0.0.1:0",
            "--inspect-listen-addr",
            HOST,
            "--persist-enabled",
            "1",
            "--database-url",
            &db.database_url,
        ])?;
        let mut state = AppState::new(config).await?;
        state.persist = state.persist.take().map(place);
        state.in_force.set_toggles(FeatureToggles {
            decisions: true,
            ..FeatureToggles::default()
        });
        let pool = state
            .persist()
            .map(|persist| persist.pool().clone())
            .ok_or_else(|| anyhow::anyhow!("persist_enabled config must yield a PersistHandle"))?;
        let shutdown = state.shutdown();
        Ok(Some(Self {
            db,
            pool,
            router: inspect_router(state),
            shutdown,
        }))
    }

    async fn cleanup(self) -> anyhow::Result<()> {
        self.shutdown.cancel();
        self.pool.close().await;
        self.db.cleanup().await
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        origin: Option<&str>,
        body: Option<Value>,
    ) -> anyhow::Result<(StatusCode, String)> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, HOST);
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))?,
            None => request.body(Body::empty())?,
        };
        let response = self.router.clone().oneshot(request).await?;
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await?;
        Ok((status, String::from_utf8(bytes.to_vec())?))
    }

    async fn get(&self, path: &str) -> anyhow::Result<Value> {
        let (status, body) = self.send("GET", path, None, None).await?;
        anyhow::ensure!(status == StatusCode::OK, "{path}: {status} {body}");
        Ok(serde_json::from_str(&body)?)
    }

    async fn decision(&self, outcome: &str) -> anyhow::Result<i64> {
        let id = self.decision_without_sources(outcome).await?;
        sqlx::query(
            "WITH asked AS (
                 INSERT INTO decisions.opportunities
                     (id, point, variant, subject_key, group_key, eligibility, first_asked_at,
                      known_until, origin)
                 SELECT gen_random_uuid(), r.point, r.question_set, 'record:' || r.id, 'task:' || r.id,
                        'eligible', r.created_at, r.created_at, 'live'
                   FROM decisions.records r WHERE r.id = $1 RETURNING id)
             INSERT INTO decisions.attempts
                 (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, record_id,
                  asked_at, took_ms)
             SELECT gen_random_uuid(), asked.id, 'active', 'fresh', 'answered', 'local/small-1', 'r1',
                    $1, now(), 440
               FROM asked",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    async fn decision_without_sources(&self, outcome: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO decisions.records
                 (point, mode, question_set, question_set_hash, model_requested, state, questions,
                  request_body, outcome, error, answers, applied, latency_ms)
             VALUES ('mail_reply_link', 'on', 'mail_reply_link_v1', 'h', 'local/small-1',
                     jsonb_build_object('reply', $2::text),
                     jsonb_build_object('which', jsonb_build_object(
                         'type', 'choice', 'instructions', $3::text,
                         'criteria', jsonb_build_object('m1', 'the first', 'none', 'none of them'))),
                     '{}', $1, CASE WHEN $1 <> 'ok' THEN $4::text END,
                     CASE WHEN $1 = 'ok' THEN '{\"which\": {\"type\": \"choice\", \"choice\": \"m1\"}}'::jsonb END,
                     CASE WHEN $1 = 'ok' THEN 'chosen' END, 400)
             RETURNING id",
        )
        .bind(outcome)
        .bind(FACT)
        .bind(QUESTION)
        .bind(FAILURE)
        .fetch_one(&self.pool)
        .await?)
    }

    async fn example(&self, role: &str, target: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO decisions.learning_sources
                 (point, source, version, writer, role, observes, reason)
             VALUES ('mail_reply_link', 'source_' || $1::text, 1, 'session', $1, 'an event', 'a test')",
        )
        .bind(role)
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "INSERT INTO decisions.learning_examples
                 (point, variant, axis, item_key, group_key, decided_at, available_at, features,
                  target, incumbent, writer, source, source_key, revision)
             VALUES ('mail_reply_link', 'mail_reply_link_v1', 'which', 'message:' || $1::text,
                     'session:' || $1::text, now(), now(), '{}', $2, 'm1', 'session', 'source_' || $1::text, $1, 1)",
        )
        .bind(role)
        .bind(target)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn asked_on_a_named_computer(&self) -> anyhow::Result<()> {
        let asked = self.decision("ok").await?;
        sqlx::query(
            "WITH computer AS (
                 INSERT INTO projects.machines (machine_uuid, name)
                 VALUES (gen_random_uuid(), $2) RETURNING machine_uuid)
             UPDATE decisions.records r
                SET point = 'lesson_supply', machine_uuid = computer.machine_uuid
               FROM computer WHERE r.id = $1",
        )
        .bind(asked)
        .bind(COMPUTER)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    fn sources_shown(detail: &Value) -> Vec<(String, String)> {
        let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
        let rows = detail["sources"].as_array().into_iter().flatten();
        let mut shown: Vec<_> = rows
            .map(|row| (text(row, "source"), text(row, "role")))
            .collect();
        shown.sort();
        shown
    }

    async fn sources_registered(&self) -> anyhow::Result<Vec<(String, String)>> {
        let mut registered: Vec<(String, String)> = sqlx::query_as(
            "SELECT source, role FROM decisions.learning_sources WHERE point = 'mail_reply_link'",
        )
        .fetch_all(&self.pool)
        .await?;
        registered.sort();
        Ok(registered)
    }
}

fn sentences_in(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) if text.contains(' ') => found.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| sentences_in(item, found)),
        Value::Object(fields) => {
            for (key, field) in fields {
                if !["label", "area", "what"].contains(&key.as_str()) {
                    sentences_in(field, found);
                }
            }
        }
        _ => {}
    }
}

fn mail(report: &Value) -> Option<&Value> {
    let points = report["points"].as_array()?;
    points.iter().find(|p| p["point"] == "mail_reply_link")
}

#[tokio::test]
async fn each_role_of_a_source_counts_only_where_it_may() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    env.decision("ok").await?;
    env.example("fit", "m1").await?;
    env.example("test_only", "none").await?;
    env.example("review", "none").await?;

    let report = env.get("/api/decisions/points?days=1").await?;
    let points = report["points"].as_array().map_or(0, Vec::len);
    assert_eq!(points, 41);
    let mail = mail(&report).ok_or_else(|| anyhow::anyhow!("no mail_reply_link"))?;
    assert_eq!(
        mail["labels"]["independent"],
        json!({"right": 1, "total": 2})
    );
    assert_eq!(mail["learning"]["examples"], 1);
    assert_eq!(mail["volume"]["asked"], 1);

    let detail = env.get("/api/decisions/points/mail_reply_link").await?;
    let roles = |of: &str| -> Vec<String> {
        let rows = detail[of].as_array().into_iter().flatten();
        let mut found: Vec<String> = rows
            .filter_map(|row| row["role"].as_str().map(str::to_owned))
            .collect();
        found.sort();
        found
    };
    assert_eq!(roles("training"), ["fit", "test_only"]);
    let shown = Env::sources_shown(&detail);
    for role in ["fit", "review", "test_only"] {
        let planted = (format!("source_{role}"), role.to_owned());
        assert!(shown.contains(&planted), "{role} is not shown: {shown:?}");
    }
    assert_eq!(shown, env.sources_registered().await?);

    assert_eq!(
        env.get("/api/decisions/model-runs").await?,
        json!({"runs": []})
    );
    let retired = env.get("/api/decisions/retired").await?;
    assert_eq!(retired["points"].as_array().map(Vec::len), Some(12));
    let refused = env
        .send("GET", "/api/decisions/points/text_origin", None, None)
        .await?;
    assert_eq!(refused.0, StatusCode::NOT_FOUND);
    assert!(refused.1.contains("\"retired\":true"));
    let window = env
        .send("GET", "/api/decisions/points?days=400", None, None)
        .await?;
    assert_eq!(window.0, StatusCode::BAD_REQUEST);
    env.cleanup().await
}

#[tokio::test]
async fn a_decision_is_shown_whole_and_an_export_holds_no_captured_text() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let id = env.decision("ok").await?;
    env.decision("schema_error").await?;
    let path = format!("/api/decisions/records/{id}/review");
    let review = |answer: &str| json!({"question_key": "which", "corrected": answer, "cause": "wording", "remedy": REMEDY});
    let outside = env.send("POST", &path, None, Some(review("none"))).await?;
    assert_eq!(outside.0, StatusCode::FORBIDDEN);
    let elsewhere = Some("https://example.com");
    let foreign = env
        .send("POST", &path, elsewhere, Some(review("none")))
        .await?;
    assert_eq!(foreign.0, StatusCode::FORBIDDEN);
    let unknown = env
        .send("POST", &path, Some(PAGE), Some(review("m9")))
        .await?;
    assert_eq!(unknown.0, StatusCode::BAD_REQUEST);
    let saved = env
        .send("POST", &path, Some(PAGE), Some(review("none")))
        .await?;
    assert_eq!(saved.0, StatusCode::OK, "{}", saved.1);

    let record = env.get(&format!("/api/decisions/records/{id}")).await?;
    assert_eq!(record["facts"]["reply"], FACT);
    assert_eq!(record["reviews"][0]["remedy"], REMEDY);
    assert_eq!(record["reviews"][0]["assisted"], true);
    let detail = env
        .get("/api/decisions/points/mail_reply_link")
        .await?
        .to_string();
    assert!(detail.contains(QUESTION) && detail.contains(FAILURE));

    let (status, export) = env
        .send(
            "GET",
            "/api/decisions/export?point=mail_reply_link",
            None,
            None,
        )
        .await?;
    assert_eq!(status, StatusCode::OK);
    for text in [FACT, QUESTION, FAILURE, REMEDY] {
        assert!(!export.contains(text), "the export holds {text}");
    }
    let export: Value = serde_json::from_str(&export)?;
    assert_eq!(
        export["details"][0]["failures"][0]["outcome"],
        "schema_error"
    );

    let back = format!("{path}?question_key=which");
    let taken = env.send("DELETE", &back, Some(PAGE), None).await?;
    assert_eq!(
        (taken.0, taken.1.as_str()),
        (StatusCode::OK, "{\"reviews\":[]}")
    );
    let again = env.send("DELETE", &back, Some(PAGE), None).await?;
    assert_eq!(again.0, StatusCode::NOT_FOUND);
    env.cleanup().await
}

#[tokio::test]
async fn an_answer_a_model_no_longer_kept_once_gave_still_opens() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let id = env.decision("ok").await?;
    sqlx::query(
        "WITH asked AS (
             SELECT id AS attempt_id, opportunity_id FROM decisions.attempts WHERE record_id = $1),
         item AS (
             INSERT INTO decisions.items
                    (opportunity_id, question_key, axis, item_key, position, target_type)
             SELECT opportunity_id, 'which', 'which', 'message:1', 0, 'choice' FROM asked
             RETURNING id, opportunity_id)
         INSERT INTO decisions.attempt_answers
                (attempt_id, item_id, opportunity_id, method, decides, artifact_id, digest, answer,
                 probability)
         SELECT asked.attempt_id, item.id, item.opportunity_id, 'learned', true, 7, 'd', 'm1', 0.9
           FROM asked JOIN item USING (opportunity_id)",
    )
    .bind(id)
    .execute(&env.pool)
    .await?;
    let record = env.get(&format!("/api/decisions/records/{id}")).await?;
    let item = &record["items"][0];
    assert_eq!(item["method"], "learned");
    assert_eq!(item["model_answer"], "m1");
    env.cleanup().await
}

#[tokio::test]
async fn an_old_decision_that_names_no_sources_shows_its_answer_and_none_of_its_text()
-> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let id = env.decision_without_sources("ok").await?;
    env.decision_without_sources("schema_error").await?;

    let record = env.get(&format!("/api/decisions/records/{id}")).await?;
    assert_eq!(record["text_held"], "sources_not_known");
    assert_eq!(record["answers"]["which"]["choice"], "m1");
    let detail = env.get("/api/decisions/points/mail_reply_link").await?;
    assert_eq!(detail["questions"][0]["text_held"], "sources_not_known");
    assert_eq!(detail["failures"][0]["outcome"], "schema_error");
    assert_eq!(detail["failures"][0]["count"], 1);
    let page = env
        .get("/api/decisions/points/mail_reply_link/records")
        .await?;
    for shown in [record, detail, page] {
        let shown = shown.to_string();
        for text in [FACT, QUESTION, FAILURE] {
            assert!(!shown.contains(text), "{text} is shown");
        }
    }
    env.cleanup().await
}

#[tokio::test]
async fn a_computers_name_and_a_free_answer_never_go_into_an_export() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    env.asked_on_a_named_computer().await?;
    env.example("fit", TOPIC).await?;
    let detail = env.get("/api/decisions/points/lesson_supply").await?;
    assert_eq!(detail["machines"][0]["machine"], COMPUTER);

    let export = env.get("/api/decisions/export").await?;
    let text = export.to_string();
    for private in [TOPIC, COMPUTER, FACT, QUESTION] {
        assert!(!text.contains(private), "the export holds {private}");
    }
    let mut sentences = Vec::new();
    sentences_in(&export, &mut sentences);
    assert!(sentences.is_empty(), "free text goes out: {sentences:?}");
    let details = export["details"].as_array().map_or(0, Vec::len);
    assert_eq!(details, 41);
    let of = |point: &str| {
        let mut details = export["details"].as_array().into_iter().flatten();
        details.find(|d| d["point"] == point).cloned()
    };
    let lesson = of("lesson_supply").ok_or_else(|| anyhow::anyhow!("no detail"))?;
    assert_eq!(lesson["computers"][0]["computer"], 1);
    let mail = of("mail_reply_link").ok_or_else(|| anyhow::anyhow!("no detail"))?;
    assert_eq!(mail["training"][0]["answer"], "other");
    env.cleanup().await
}

#[tokio::test]
async fn on_the_local_fallback_nothing_is_shown_and_no_review_is_stored() -> anyhow::Result<()> {
    let Some(env) = Env::boot_on(PersistHandle::into_local_fallback).await? else {
        return Ok(());
    };
    let id = env.decision("ok").await?;
    let review = format!("/api/decisions/records/{id}/review");
    let body = json!({"question_key": "which", "corrected": "none", "cause": "wording"});
    let withdraw = format!("{review}?question_key=which");
    let refused = [
        env.send("POST", &review, Some(PAGE), Some(body)).await?,
        env.send("DELETE", &withdraw, Some(PAGE), None).await?,
        env.send("GET", "/api/decisions/points", None, None).await?,
        env.send("GET", "/api/decisions/model-runs", None, None)
            .await?,
        env.send("GET", &format!("/api/decisions/records/{id}"), None, None)
            .await?,
    ];
    for (status, answer) in refused {
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");
        let answer: Value = serde_json::from_str(&answer)?;
        let why = answer["error"].as_str().unwrap_or_default();
        assert!(why.contains("local fallback database"), "{why}");
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM decisions.evidence")
        .fetch_one(&env.pool)
        .await?;
    assert_eq!(stored, 0);
    env.cleanup().await
}
