use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::llm::decisions::point::{Decider, noul};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{Question, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle, seed_project};

pub struct Stage {
    pub persist: PersistHandle,
    pub server: MockServer,
    _db: TestDbHandle,
}

pub async fn stage() -> anyhow::Result<Option<Stage>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    on(factory.acquire().await?).await.map(Some)
}

pub async fn stage_of_its_own() -> anyhow::Result<Option<Stage>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    on(factory.acquire_isolated().await?).await.map(Some)
}

async fn on(db: TestDbHandle) -> anyhow::Result<Stage> {
    Ok(Stage {
        persist: db.persist().await?,
        server: MockServer::start().await,
        _db: db,
    })
}

impl Stage {
    pub async fn answers(&self, status: u16, answers: Value) {
        self.server.reset().await;
        Mock::given(method("POST"))
            .and(path(typed_stub::PATH))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(json!({ "model": "small-1", "answers": answers })),
            )
            .mount(&self.server)
            .await;
    }

    pub async fn never_answers(&self) {
        self.server.reset().await;
        Mock::given(method("POST"))
            .and(path(typed_stub::PATH))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&self.server)
            .await;
    }

    pub fn decider(&self, point: &'static str) -> Decider {
        self.decider_in(point, DecisionMode::On)
    }

    pub fn decider_in(&self, point: &'static str, mode: DecisionMode) -> Decider {
        Decider::with_mode(
            &self.persist,
            &typed_stub::overlay(&self.server.uri()),
            point,
            mode,
        )
    }

    pub async fn session(&self) -> anyhow::Result<i64> {
        let name = format!("capture/{}", Uuid::new_v4().simple());
        let project = seed_project(self.persist.pool(), &name).await?;
        Ok(sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind, client)
             VALUES ($1, $2, now(), now(), 'interactive', 'claude') RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(project)
        .fetch_one(self.persist.pool())
        .await?)
    }

    pub async fn row(&self, sql: &'static str, of: Uuid) -> anyhow::Result<Value> {
        super::settled(&self.persist).await;
        Ok(sqlx::query_scalar(sql)
            .bind(of)
            .fetch_one(self.persist.pool())
            .await?)
    }
}

pub fn yes(p: f64) -> Value {
    json!({ "type": "noul", "noul": p })
}

pub fn asks(keys: &[&str]) -> BTreeMap<String, Question> {
    keys.iter()
        .map(|key| ((*key).to_owned(), noul("Is it so?", "It is.", "It is not.")))
        .collect()
}

pub const ATTEMPT: &str = "SELECT to_jsonb(t) || jsonb_build_object(
        'eligibility', o.eligibility, 'subject_key', o.subject_key, 'group_key', o.group_key,
        'session_kind', o.role, 'client', o.client, 'features', s.features,
        'state', s.state,
        'items', (SELECT jsonb_object_agg(i.question_key, to_jsonb(i)) FROM decisions.items i
                   WHERE i.opportunity_id = o.id),
        'answers', (SELECT jsonb_object_agg(i.question_key, to_jsonb(w))
                      FROM decisions.attempt_answers w JOIN decisions.items i ON i.id = w.item_id
                     WHERE w.attempt_id = t.id),
        'effects', (SELECT jsonb_object_agg(coalesce(i.question_key, 'the call'), to_jsonb(e))
                      FROM decisions.effects e LEFT JOIN decisions.items i ON i.id = e.item_id
                     WHERE e.attempt_id = t.id))
   FROM decisions.attempts t
   JOIN decisions.opportunities o ON o.id = t.opportunity_id
   JOIN decisions.snapshots s ON s.opportunity_id = o.id
  WHERE t.id = $1";
