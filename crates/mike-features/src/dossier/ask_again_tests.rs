use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use tokio::time::Instant;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::{EVERY, Hourly, interjection_kinds, undecided_sessions};
use crate::dossier::build::{BuildConfig, build_sessions};
use crate::dossier::directive_point;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::env::DecisionEnv;
use crate::settings::SettingsOverlay;
use crate::steerer::fleet::interjection_backfill::Tally;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

const READ_AS_A_PROBE: &str = "Reply with only the names of the failing tests";
const PUSH_BACK: &str = "read the review and please push back where it is wrong";
const NO_PUSH: &str = "don't push anything before I have read it";
const COMMIT: &str = "please commit the parser on its own";
const NO_MERGE: &str = "I hoped to open it and then merge, but hold the merge";

pub(crate) struct Fixture {
    db: TestDbHandle,
    pub(crate) persist: PersistHandle,
    project: i64,
    pub(crate) server: MockServer,
    down: Arc<AtomicBool>,
    started: DateTime<Utc>,
}

fn said(sentence: &str) -> &'static str {
    match sentence {
        PUSH_BACK => "neither",
        COMMIT => "authorises_now",
        _ => "forbids",
    }
}

fn answer(state: &Value, key: &str, question: &Value) -> Value {
    if question["type"] == "noul" {
        return json!({"type": "noul", "noul": 0.05});
    }
    let choice = state["units"][key]["sentence"]
        .as_str()
        .map_or("stage_correction", said);
    json!({"type": "choice", "choice": choice, "probabilities": {choice: 0.9}})
}

fn answers(request: &Request) -> Value {
    let body: Value = request.body_json().unwrap_or_default();
    let answers: Map<String, Value> = body["questions"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, question)| (key.clone(), answer(&body["state"], key, question)))
        .collect();
    json!({
        "id": "stub", "model": "test/decider", "answers": answers,
        "usage": {"input_tokens": 1, "output_tokens": 1, "cost": 0.0001}
    })
}

impl Fixture {
    pub(crate) async fn with_the_decider_down() -> anyhow::Result<Option<Self>> {
        let Some(db) = acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let persist = db.persist().await?;
        let project = seed_project(persist.pool(), "/srv/ask-again").await?;
        let down = Arc::new(AtomicBool::new(true));
        let server = MockServer::start().await;
        let is_down = down.clone();
        Mock::given(method("POST"))
            .respond_with(move |request: &Request| {
                if is_down.load(Ordering::SeqCst) {
                    ResponseTemplate::new(503)
                } else {
                    ResponseTemplate::new(200).set_body_json(answers(request))
                }
            })
            .mount(&server)
            .await;
        Ok(Some(Self {
            db,
            persist,
            project,
            server,
            down,
            started: Utc::now() - chrono::Duration::hours(2),
        }))
    }

    pub(crate) fn comes_back(&self) {
        self.down.store(false, Ordering::SeqCst);
    }

    fn goes_down(&self) {
        self.down.store(true, Ordering::SeqCst);
    }

    fn env(&self, overlay: SettingsOverlay) -> anyhow::Result<DecisionEnv> {
        let client = OpenRouterClient::new(
            "sk-test".to_owned(),
            "test/decider".to_owned(),
            Some(self.server.uri()),
            None,
        )?;
        Ok(DecisionEnv::new(
            client,
            self.persist.clone(),
            true,
            Arc::new(overlay),
        ))
    }

    async fn calls(&self) -> usize {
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
        let now = Utc::now();
        let cfg = BuildConfig {
            settle: chrono::Duration::minutes(30),
            decisions: env.cloned(),
            finish_checks_since: now - chrono::Duration::days(2),
        };
        build_sessions(&self.persist, sessions, now, &cfg).await?;
        Ok(())
    }

    async fn undecided(&self, env: &DecisionEnv) -> anyhow::Result<Vec<i64>> {
        Ok(undecided_sessions(env, chrono::Duration::hours(48), Utc::now()).await?)
    }

    async fn pass(&self, env: &DecisionEnv) -> anyhow::Result<Vec<i64>> {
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
            "SELECT (data->>'class') || ' ' || (data->>'polarity'), status, data->>'decided_by'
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

type Directive = (String, String, Option<String>);

fn row(directive: &str, status: &str, decided_by: Option<&str>) -> Directive {
    (
        directive.to_owned(),
        status.to_owned(),
        decided_by.map(str::to_owned),
    )
}

fn kind(kind: &str, rule: &str) -> (String, String) {
    (kind.to_owned(), rule.to_owned())
}

#[tokio::test]
async fn a_later_answer_corrects_the_directive_and_the_probe_kind_of_the_word_rule()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let probe = f.session(None).await?;
    f.prompt(probe, 0, READ_AS_A_PROBE).await?;
    let told = f.session(None).await?;
    f.prompt(told, 0, PUSH_BACK).await?;

    f.build(&[probe, told], Some(&env)).await?;
    assert_eq!(f.kind(probe).await?, kind("print", "probe"));
    let word_rule = vec![row("push allow", "open", None)];
    assert_eq!(f.directives(told).await?, word_rule);

    assert_eq!(f.pass(&env).await?, vec![probe, told]);
    assert_eq!(f.kind(probe).await?, kind("print", "probe"));
    assert_eq!(f.directives(told).await?, word_rule);

    f.comes_back();
    assert_eq!(f.pass(&env).await?, vec![probe, told]);
    assert_eq!(f.kind(probe).await?, kind("unknown", "probe_rejected"));
    assert_eq!(
        f.directives(told).await?,
        vec![row("push allow", "withdrawn", Some("jev"))]
    );
    assert_eq!(f.undecided(&env).await?, Vec::<i64>::new());
    f.cleanup().await
}

#[tokio::test]
async fn a_later_answer_gives_back_what_the_word_rule_closed_and_keeps_what_it_confirms()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(None).await?;
    for (minute, text) in (0..).zip([NO_PUSH, COMMIT, PUSH_BACK, NO_MERGE]) {
        f.prompt(session, minute, text).await?;
    }
    f.build(&[session], Some(&env)).await?;
    assert_eq!(
        f.directives(session).await?,
        vec![
            row("push forbid", "superseded", None),
            row("commit allow", "open", None),
            row("push allow", "open", None),
            row("merge allow", "open", None),
        ]
    );

    f.comes_back();
    f.pass(&env).await?;
    let settled = vec![
        row("push forbid", "open", Some("jev")),
        row("commit allow", "open", Some("jev")),
        row("push allow", "withdrawn", Some("jev")),
        row("merge allow", "withdrawn", Some("jev")),
        row("merge forbid", "open", Some("jev")),
    ];
    assert_eq!(f.directives(session).await?, settled);

    let calls = f.calls().await;
    f.goes_down();
    directive_point::forget_answers_for_test();
    f.build(&[session], Some(&env)).await?;
    f.build(&[session], None).await?;
    assert_eq!(f.directives(session).await?, settled);
    assert_eq!(
        f.calls().await,
        calls,
        "a settled directive is not asked about"
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_point_that_is_switched_off_leaves_the_word_rule_as_it_is() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let mut overlay = SettingsOverlay::default();
    for point in ["directive", "probe_session", "correction_classifier"] {
        overlay
            .decisions_point_modes
            .insert(point.to_owned(), "off".to_owned());
    }
    let env = f.env(overlay)?;
    let session = f.session(None).await?;
    f.prompt(session, 0, READ_AS_A_PROBE).await?;
    f.prompt(session, 1, PUSH_BACK).await?;
    f.build(&[session], Some(&env)).await?;
    assert_eq!(f.kind(session).await?, kind("print", "probe"));
    assert_eq!(
        f.directives(session).await?,
        vec![row("push allow", "open", None)]
    );
    assert_eq!(f.undecided(&env).await?, Vec::<i64>::new());
    assert_eq!(
        interjection_kinds(&env, Utc::now()).await?,
        Tally::default()
    );
    assert_eq!(f.calls().await, 0);
    f.cleanup().await
}

#[tokio::test]
async fn the_hourly_pass_fills_the_kind_of_stored_interjections_only() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(Some("temet_work")).await?;
    let mut requests = Vec::new();
    for (minute, text) in (0..).zip([
        "Review the pull request.",
        "why are you as a reviewer rerunning the tests",
        "that was the wrong branch",
        "carry on",
        "and now the docs",
        "a prompt the intake never recorded",
    ]) {
        requests.push(f.prompt(session, minute, text).await?);
    }
    sqlx::query(
        "UPDATE memory.operator_turns SET final_assistant_text = 'answer to: ' || user_prompt",
    )
    .execute(f.persist.pool())
    .await?;
    let old = f.session(Some("temet_work")).await?;
    f.prompt(old, 0, "Review the other one.").await?;
    let too_old = f.prompt(old, -4 * 24 * 60, "from last week").await?;
    let stored = [
        (requests[1], "why are you as a reviewer rerunning the tests"),
        (requests[2], "that was the wrong branch"),
        (too_old, "from last week"),
    ];
    for (request, text) in stored {
        assert!(
            f.persist
                .dossier()
                .record_interjection(request, text)
                .await?
        );
    }

    let down = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!((down.found, down.classified), (1, 0));
    assert_eq!(f.calls().await, 1, "the pass stops when nobody answers");
    assert_eq!(f.kinds_of_interjections().await?, vec![None, None, None]);

    f.comes_back();
    let up = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!((up.found, up.classified), (2, 2));
    let filled = Some("stage_correction".to_owned());
    assert_eq!(
        f.kinds_of_interjections().await?,
        vec![filled.clone(), filled, None]
    );
    let asked = f.server.received_requests().await.unwrap_or_default();
    let last: Value = asked
        .last()
        .map(|request| request.body_json())
        .transpose()?
        .unwrap_or_default();
    assert_eq!(
        last["state"]["prior_turn_end"],
        "answer to: why are you as a reviewer rerunning the tests"
    );
    assert_eq!(
        interjection_kinds(&env, Utc::now()).await?,
        Tally::default()
    );
    f.cleanup().await
}

#[test]
fn the_pass_is_due_once_an_hour() {
    let start = Instant::now();
    let mut hourly = Hourly::first_at(start + Duration::from_secs(600));
    assert!(!hourly.take_due(start));
    let first = start + Duration::from_secs(600);
    assert!(hourly.take_due(first));
    assert!(!hourly.take_due(first + EVERY - Duration::from_secs(1)));
    assert_eq!(hourly.due(), first + EVERY);
    assert!(hourly.take_due(first + EVERY));
}
