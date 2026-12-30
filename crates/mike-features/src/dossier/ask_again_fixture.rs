use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::ask_again::undecided_sessions;
use crate::dossier::asking::Asking;
use crate::dossier::build::{BuildConfig, BuildReport, build_sessions};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::typed_stub;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, acquire_ephemeral_db, seed_project_once,
};

pub(crate) const READ_AS_A_PROBE: &str = "Reply with only the names of the failing tests";
pub(crate) const PUSH_BACK: &str = "read the review and please push back where it is wrong";
pub(crate) const NO_PUSH: &str = "don't push anything before I have read it";
pub(crate) const COMMIT: &str = "please commit the parser on its own";
const LEFT_OUT: &str = "left out";
pub(crate) const TOO_SLOW: &str = "too slow";
pub(crate) const REFUSED: &str = "too long to read";
const LIMIT: Duration = Duration::from_millis(200);
const LONGER_THAN_THE_LIMIT: Duration = Duration::from_millis(1500);
pub(crate) const NO_MERGE: &str = "I hoped to open it and then merge, but hold the merge";

pub(crate) struct Fixture {
    db: TestDbHandle,
    pub(crate) persist: PersistHandle,
    project: i64,
    pub(crate) server: MockServer,
    down: Arc<AtomicBool>,
    pub(crate) unusable: Arc<AtomicBool>,
    pub(crate) slow: Arc<AtomicBool>,
    started: DateTime<Utc>,
}

fn said(sentence: &str) -> &'static str {
    match sentence {
        PUSH_BACK => "neither",
        COMMIT => "authorises_now",
        _ if sentence.contains("the reviewer") => "neither",
        _ if sentence.contains("when green") => "authorises_now",
        _ => "forbids",
    }
}

fn asked_about(request: &Request) -> String {
    let body: Value = request.body_json().unwrap_or_default();
    body["state"]["operator_next_message"]
        .as_str()
        .map_or_else(|| body.to_string(), str::to_owned)
}

fn reply(request: &Request, unusable: bool, slow_ones_wait: bool) -> ResponseTemplate {
    let asked = asked_about(request);
    if asked.contains(REFUSED) {
        return ResponseTemplate::new(422);
    }
    let answered = ResponseTemplate::new(200).set_body_json(answers(request, unusable));
    if slow_ones_wait && asked.contains(TOO_SLOW) {
        answered.set_delay(LONGER_THAN_THE_LIMIT)
    } else {
        answered
    }
}

fn answer(state: &Value, key: &str, question: &Value, unusable: bool) -> Option<Value> {
    let asked_about = [
        &state["units"][key]["sentence"],
        &state["sessions"][key]["first_prompt"],
    ]
    .into_iter()
    .find_map(Value::as_str);
    if asked_about.is_some_and(|text| text.contains(LEFT_OUT)) {
        return None;
    }
    if unusable {
        return Some(json!({"type": "choice", "choice": "unclear", "probabilities": {}}));
    }
    if question["type"] == "noul" {
        return Some(json!({"type": "noul", "noul": 0.05}));
    }
    let choice = state["units"][key]["sentence"]
        .as_str()
        .map_or("stage_correction", said);
    Some(json!({"type": "choice", "choice": choice, "probabilities": {choice: 0.9}}))
}

fn answers(request: &Request, unusable: bool) -> Value {
    let body: Value = request.body_json().unwrap_or_default();
    let answers: Map<String, Value> = body["questions"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, question)| {
            let said = answer(&body["state"], key, question, unusable)?;
            Some((key.clone(), said))
        })
        .collect();
    json!({
        "id": "stub", "model": "test/decider", "answers": answers,
        "usage": {"input_tokens": 1, "output_tokens": 1, "cost": 0.0001}
    })
}

impl Fixture {
    pub(crate) async fn with_the_decider_down() -> anyhow::Result<Option<Self>> {
        match acquire_ephemeral_db().await? {
            Some(db) => Self::on(db).await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn for_its_own_sessions() -> anyhow::Result<Option<Self>> {
        match TestDb::bootstrap().await? {
            Some(server) => Self::on(server.acquire_shared().await?).await.map(Some),
            None => Ok(None),
        }
    }

    async fn on(db: TestDbHandle) -> anyhow::Result<Self> {
        let persist = db.persist().await?;
        let project = seed_project_once(persist.pool(), "/srv/ask-again").await?;
        let down = Arc::new(AtomicBool::new(true));
        let server = MockServer::start().await;
        let is_down = down.clone();
        let unusable = Arc::new(AtomicBool::new(false));
        let is_unusable = unusable.clone();
        let slow = Arc::new(AtomicBool::new(true));
        let is_slow = slow.clone();
        Mock::given(method("POST"))
            .respond_with(move |request: &Request| {
                if is_down.load(Ordering::SeqCst) {
                    ResponseTemplate::new(503)
                } else {
                    let unusable = is_unusable.load(Ordering::SeqCst);
                    reply(request, unusable, is_slow.load(Ordering::SeqCst))
                }
            })
            .mount(&server)
            .await;
        Ok(Self {
            db,
            persist,
            project,
            server,
            down,
            unusable,
            slow,
            started: Utc::now() - chrono::Duration::hours(2),
        })
    }

    pub(crate) fn comes_back(&self) {
        self.down.store(false, Ordering::SeqCst);
    }

    pub(crate) fn goes_down(&self) {
        self.down.store(true, Ordering::SeqCst);
    }

    pub(crate) fn env(&self, mut overlay: SettingsOverlay) -> anyhow::Result<DecisionEnv> {
        typed_stub::answer_from(&mut overlay, &self.server.uri());
        Ok(self.env_as_set(overlay))
    }

    fn env_as_set(&self, overlay: SettingsOverlay) -> DecisionEnv {
        DecisionEnv::new(self.persist.clone(), true, Arc::new(overlay))
    }

    pub(crate) fn env_of_the_local_model(&self) -> DecisionEnv {
        self.env_as_set(SettingsOverlay {
            decisions_local_url: self.server.uri(),
            decisions_local_model: "test/decider".to_owned(),
            ..SettingsOverlay::default()
        })
    }

    pub(crate) fn impatient_env(&self) -> anyhow::Result<DecisionEnv> {
        let mut overlay = typed_stub::overlay(&self.server.uri());
        typed_stub::answer_within(&mut overlay, LIMIT);
        Ok(self.env_as_set(overlay))
    }

    pub(crate) async fn quoted(&self, session: i64) -> anyhow::Result<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT (d.data->>'class') || ' ' || COALESCE(d.data->>'polarity', d.data->>'read_as'),
                    substr(t.user_prompt, (d.data->'span'->>0)::int + 1,
                           (d.data->'span'->>1)::int - (d.data->'span'->>0)::int)
               FROM memory.dossier_entries d
               JOIN memory.operator_turns t ON t.id = d.operator_turn_id
              WHERE d.session_id = $1 AND d.kind = 'directive' AND d.status = 'open'
              ORDER BY d.effective_at, d.id",
        )
        .bind(session)
        .fetch_all(self.persist.pool())
        .await?)
    }

    pub(crate) async fn calls(&self) -> usize {
        self.server
            .received_requests()
            .await
            .map_or(0, |requests| requests.len())
    }

    pub(crate) async fn session(&self, launcher: Option<&str>) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, launcher, launcher_rule)
             VALUES (gen_random_uuid(), $1, $2, now(), $3, $4) RETURNING id",
        )
        .bind(self.project)
        .bind(self.started)
        .bind(launcher)
        .bind(launcher.map(|_| "temet_cwd"))
        .fetch_one(self.persist.pool())
        .await?)
    }

    pub(crate) async fn prompt(
        &self,
        session: i64,
        minute: i64,
        text: &str,
    ) -> anyhow::Result<i64> {
        let at = self.started + chrono::Duration::minutes(minute);
        let (request, turn): (i64, i64) = sqlx::query_as(
            "WITH asked AS (
                 INSERT INTO requests.requests (
                     session_id, project_id, method_id, path, is_streaming, message_count,
                     is_tool_loop, status_id, params, last_user_message, human_prompt,
                     turn_type_id, turn_origin_id, created_at, completed_at)
                 SELECT $1, $2, rm.id, '/v1/messages', false, 0, false, rs.id, '{}', '', $3,
                        rtt.id, rto.id, $4, $4
                   FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                        requests.turn_origins rto
                  WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
                    AND rto.code = 'primary'
                 RETURNING id)
             INSERT INTO memory.operator_turns
                    (session_id, project_id, start_request_id, end_request_id, created_at,
                     closed_at, user_prompt)
             SELECT $1, $2, asked.id, asked.id, $4, $4 + interval '30 seconds', $3
               FROM asked
             RETURNING start_request_id, id",
        )
        .bind(session)
        .bind(self.project)
        .bind(text)
        .bind(at)
        .fetch_one(self.persist.pool())
        .await?;
        sqlx::query("UPDATE requests.requests SET operator_turn_id = $1 WHERE id = $2")
            .bind(turn)
            .bind(request)
            .execute(self.persist.pool())
            .await?;
        Ok(request)
    }

    pub(crate) async fn build(
        &self,
        sessions: &[i64],
        env: Option<&DecisionEnv>,
    ) -> anyhow::Result<()> {
        self.built(sessions, env).await?;
        Ok(())
    }

    pub(crate) async fn build_and_hear(
        &self,
        sessions: &[i64],
        env: &DecisionEnv,
    ) -> anyhow::Result<Asking> {
        Ok(self.built(sessions, Some(env)).await?.asking)
    }

    async fn built(
        &self,
        sessions: &[i64],
        env: Option<&DecisionEnv>,
    ) -> anyhow::Result<BuildReport> {
        let now = Utc::now();
        let cfg = BuildConfig {
            settle: chrono::Duration::minutes(30),
            decisions: env.cloned(),
            finish_checks_since: now - chrono::Duration::days(2),
        };
        Ok(build_sessions(&self.persist, sessions, now, &cfg).await?)
    }

    pub(crate) async fn undecided(&self, env: &DecisionEnv) -> anyhow::Result<Vec<i64>> {
        let mut sessions = self.in_the_order_of_the_pass(env).await?;
        sessions.sort_unstable();
        Ok(sessions)
    }

    pub(crate) async fn in_the_order_of_the_pass(
        &self,
        env: &DecisionEnv,
    ) -> anyhow::Result<Vec<i64>> {
        Ok(undecided_sessions(env, chrono::Duration::hours(48), Utc::now()).await?)
    }

    pub(crate) async fn pass(&self, env: &DecisionEnv) -> anyhow::Result<Vec<i64>> {
        let sessions = self.undecided(env).await?;
        self.build(&sessions, Some(env)).await?;
        Ok(sessions)
    }

    pub(crate) async fn kind(&self, session: i64) -> anyhow::Result<(String, String)> {
        Ok(
            sqlx::query_as("SELECT kind, kind_rule FROM sessions.sessions WHERE id = $1")
                .bind(session)
                .fetch_one(self.persist.pool())
                .await?,
        )
    }

    pub(crate) async fn directives(&self, session: i64) -> anyhow::Result<Vec<Directive>> {
        Ok(sqlx::query_as(
            "SELECT (data->>'class') || ' ' || COALESCE(data->>'polarity', data->>'read_as'),
                    status, data->>'decided_by'
               FROM memory.dossier_entries
              WHERE session_id = $1 AND kind = 'directive'
              ORDER BY effective_at, id",
        )
        .bind(session)
        .fetch_all(self.persist.pool())
        .await?)
    }

    pub(crate) async fn kinds_of_interjections(&self) -> anyhow::Result<Vec<Option<String>>> {
        Ok(
            sqlx::query_scalar("SELECT kind FROM memory.interjections ORDER BY request_id")
                .fetch_all(self.persist.pool())
                .await?,
        )
    }

    pub(crate) async fn cleanup(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

pub(crate) type Directive = (String, String, Option<String>);

pub(crate) fn row(directive: &str, status: &str, decided_by: Option<&str>) -> Directive {
    (
        directive.to_owned(),
        status.to_owned(),
        decided_by.map(str::to_owned),
    )
}

pub(crate) fn kind(kind: &str, rule: &str) -> (String, String) {
    (kind.to_owned(), rule.to_owned())
}
