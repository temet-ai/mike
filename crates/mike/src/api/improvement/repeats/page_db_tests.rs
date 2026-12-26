use std::time::Duration;

use axum::extract::{Query, State};
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::{RepeatsQuery, get_repeats};
use crate::config::ProxyConfig;
use crate::llm::decisions::typed_stub;
use crate::state::AppState;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_project, seed_session_turns,
};

const CENTRE: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
const NEAR: [f32; 4] = [0.8, 0.6, 0.0, 0.0];
const OPPOSITE: [f32; 4] = [0.8, -0.6, 0.0, 0.0];
const ASIDE: [f32; 4] = [0.8, 0.0, 0.6, 0.0];

#[derive(Default)]
pub(super) struct Model {
    pub(super) after: Duration,
    pub(super) refuses: Option<&'static str>,
    pub(super) fails_on: Option<&'static str>,
}

impl Respond for Model {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let asked = body["state"].to_string();
        if self.fails_on.is_some_and(|text| asked.contains(text)) {
            return ResponseTemplate::new(400);
        }
        let answers: serde_json::Map<String, Value> = body["state"]["pairs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|pair| {
                let is_refused = self
                    .refuses
                    .is_some_and(|text| pair["message_a"] == text || pair["message_b"] == text);
                let answer = if is_refused {
                    json!({"type": "refusal"})
                } else {
                    json!({"type": "noul", "noul": 0.95})
                };
                (format!("pair_{}", pair["pair"]), answer)
            })
            .collect();
        ResponseTemplate::new(200)
            .set_delay(self.after)
            .set_body_json(json!({
                "model": "small-1",
                "answers": answers,
                "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
            }))
    }
}

pub(super) struct World {
    db: TestDbHandle,
    jev: MockServer,
    pub(super) state: AppState,
}

impl World {
    pub(super) async fn without_messages(model: Model) -> anyhow::Result<Option<Self>> {
        let Some(db) = acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let jev = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(typed_stub::PATH))
            .respond_with(model)
            .mount(&jev)
            .await;
        let state = mike_on(&db, &jev).await?;
        Ok(Some(Self { db, jev, state }))
    }

    async fn with_three_messages(model: Model) -> anyhow::Result<Option<Self>> {
        let Some(world) = Self::without_messages(model).await? else {
            return Ok(None);
        };
        world
            .says("harbour", 20, "put the log on one page", CENTRE)
            .await?;
        world
            .says("ferry", 12, "one page for the log please", NEAR)
            .await?;
        world
            .says("ferry", 3, "the log belongs on a single page", OPPOSITE)
            .await?;
        Ok(Some(world))
    }

    async fn another_mike(&self) -> anyhow::Result<AppState> {
        mike_on(&self.db, &self.jev).await
    }

    pub(super) async fn says(
        &self,
        project: &str,
        days_ago: i32,
        text: &str,
        towards: [f32; 4],
    ) -> anyhow::Result<()> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        let pool = persist.pool();
        let folder = format!("/srv/{project}-{}", Uuid::new_v4().simple());
        let project = seed_project(pool, &folder).await?;
        let session = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             VALUES ($1, $2, now(), now())",
        )
        .bind(session)
        .bind(project)
        .execute(pool)
        .await?;
        seed_session_turns(pool, &session.to_string(), project, 1).await?;
        let mut vector = vec![0.0f32; 768];
        vector[..4].copy_from_slice(&towards);
        sqlx::query(
            "WITH said AS (
                 UPDATE memory.operator_turns t
                    SET user_prompt = $2, reaction = 'redirected',
                        created_at = now() - make_interval(days => $3)
                   FROM sessions.sessions s
                  WHERE s.id = t.session_id AND s.session_uuid = $1
              RETURNING t.id, t.session_id),
             facts AS (
                 INSERT INTO memory.turn_facts (
                     operator_turn_id, session_id, builder_version, built_at, max_request_id,
                     prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
                     text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
                     ended_on_version)
                 SELECT id, session_id, 'v', now(), 1, 'genuine', 'genuine', 'pending', 'pending',
                        0, 0, false, false, 'next_prompt', 'none', 'v'
                   FROM said)
             INSERT INTO memory.operator_turn_chunks
                 (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model)
             SELECT said.id, 0, r.id, $2, $4::real[]::vector, 'test-model'
               FROM said, memory.chunk_roles r WHERE r.code = 'prompt'",
        )
        .bind(session)
        .bind(text)
        .bind(days_ago)
        .bind(vector)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub(super) async fn answers_kept(&self) -> anyhow::Result<(i64, i64)> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        Ok(
            sqlx::query_as("SELECT count(*), count(same) FROM eval.repeat_pair_answers")
                .fetch_one(persist.pool())
                .await?,
        )
    }

    pub(super) async fn turns_named(&self) -> anyhow::Result<(i64, i64)> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        crate::llm::decisions::trace::settled(persist).await;
        Ok(sqlx::query_as(
            "WITH named AS (
                 SELECT DISTINCT s.id::bigint AS id
                   FROM decisions.snapshots n
                  CROSS JOIN LATERAL jsonb_to_recordset(n.sources) AS s (kind text, id text)
                  WHERE s.kind = 'turn')
             SELECT count(n.id), count(*)
               FROM memory.operator_turns t LEFT JOIN named n ON n.id = t.id",
        )
        .fetch_one(persist.pool())
        .await?)
    }

    async fn model_was_asked(&self) -> anyhow::Result<()> {
        tokio::time::timeout(Duration::from_secs(20), async {
            while self.model_calls().await == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        Ok(())
    }

    pub(super) async fn last_result_ages_by_two_days(&self) -> anyhow::Result<()> {
        self.change(
            "UPDATE eval.repeat_results SET computed_at = computed_at - interval '2 days'",
            &[],
        )
        .await
    }

    async fn answers_are_locked(&self) -> anyhow::Result<sqlx::Transaction<'_, sqlx::Postgres>> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        let mut held = persist.pool().begin().await?;
        sqlx::query("LOCK TABLE eval.repeat_pair_answers IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *held)
            .await?;
        Ok(held)
    }

    async fn last_result_is_of_another_version(&self) -> anyhow::Result<()> {
        self.change(
            "UPDATE eval.repeat_results SET result = '{\"weeks\": 12}'",
            &[],
        )
        .await
    }

    async fn kept_turns(&self) -> anyhow::Result<Option<i64>> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        Ok(
            sqlx::query_scalar("SELECT (result ->> 'turns')::bigint FROM eval.repeat_results")
                .fetch_one(persist.pool())
                .await?,
        )
    }

    async fn pairs_asked(&self) -> Vec<Vec<String>> {
        self.jev
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .map(|request| {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                let pairs = body["state"]["pairs"].as_array().cloned();
                pairs
                    .unwrap_or_default()
                    .iter()
                    .map(Value::to_string)
                    .collect()
            })
            .collect()
    }

    pub(super) async fn change(&self, sql: &'static str, with: &[&str]) -> anyhow::Result<()> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        let mut query = sqlx::query(sql);
        for value in with {
            query = query.bind(*value);
        }
        query.execute(persist.pool()).await?;
        Ok(())
    }

    pub(super) async fn model_calls(&self) -> usize {
        self.jev.received_requests().await.unwrap_or_default().len()
    }

    async fn recorded_calls(&self) -> anyhow::Result<i64> {
        let persist = self
            .state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("no database"))?;
        Ok(sqlx::query_scalar("SELECT count(*) FROM decisions.records")
            .fetch_one(persist.pool())
            .await?)
    }

    pub(super) async fn close(self) -> anyhow::Result<()> {
        self.state.shutdown().cancel();
        settled(&self.state).await;
        self.db.cleanup().await
    }
}

async fn mike_on(db: &TestDbHandle, jev: &MockServer) -> anyhow::Result<AppState> {
    let config = ProxyConfig::for_tests_in_memory();
    let mut state = AppState::new(config).await?;
    state.persist = Some(db.persist().await?);
    state
        .in_force
        .update_settings(|settings| typed_stub::answer_from(settings, &jev.uri()));
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.decisions = true;
    state.in_force.set_toggles(toggles);
    Ok(state)
}

pub(super) async fn page(state: &AppState, weeks: i64) -> anyhow::Result<Value> {
    let query = RepeatsQuery {
        weeks: Some(weeks),
        ..RepeatsQuery::default()
    };
    let response = get_repeats(State(state.clone()), Query(query)).await;
    anyhow::ensure!(response.status().is_success(), "{}", response.status());
    let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    Ok(serde_json::from_slice(&body)?)
}

pub(super) async fn settled(state: &AppState) {
    state.tracker().close();
    state.tracker().wait().await;
}

#[tokio::test]
async fn page_when_the_model_has_not_answered_yet_is_already_there() -> anyhow::Result<()> {
    let Some(world) = World::with_three_messages(Model {
        after: Duration::from_secs(600),
        ..Model::default()
    })
    .await?
    else {
        return Ok(());
    };

    let shown = page(&world.state, 12).await?;
    let calls_that_ended = world.recorded_calls().await?;
    world.model_was_asked().await?;
    world.close().await?;

    assert_eq!(shown["turns"], 3);
    assert_eq!(calls_that_ended, 0, "the page waited for a model call");
    Ok(())
}

#[tokio::test]
async fn pair_judged_once_is_not_judged_again() -> anyhow::Result<()> {
    let Some(world) = World::with_three_messages(Model::default()).await? else {
        return Ok(());
    };

    page(&world.state, 12).await?;
    settled(&world.state).await;
    world.last_result_ages_by_two_days().await?;
    page(&world.state, 12).await?;
    settled(&world.state).await;
    let renewed = page(&world.state, 12).await?;
    let of_eleven_weeks = page(&world.state, 11).await?;
    let calls = world.model_calls().await;
    world.close().await?;

    assert_eq!(renewed["groups"][0]["n"], 3);
    assert_eq!(of_eleven_weeks["groups"][0]["n"], 3);
    assert_eq!(calls, 1);
    Ok(())
}

#[tokio::test]
async fn old_result_is_shown_at_once_and_renewed_by_one_of_two_mikes() -> anyhow::Result<()> {
    let Some(world) = World::with_three_messages(Model::default()).await? else {
        return Ok(());
    };
    let other = world.another_mike().await?;
    page(&world.state, 12).await?;
    settled(&world.state).await;
    world
        .says("harbour", 1, "keep the log to one page", ASIDE)
        .await?;
    world.last_result_ages_by_two_days().await?;

    let renewals_wait = world.answers_are_locked().await?;
    let (here, there) = tokio::try_join!(page(&world.state, 12), page(&other, 12))?;
    renewals_wait.commit().await?;
    settled(&world.state).await;
    settled(&other).await;
    let renewed = page(&other, 12).await?;
    settled(&other).await;
    let asked = world.pairs_asked().await;
    world.close().await?;

    assert_eq!(here["groups"][0]["n"], 3);
    assert_eq!(here["computed_at"], there["computed_at"]);
    assert_eq!(renewed["groups"][0]["n"], 4);
    assert_eq!(asked.len(), 2, "one call before the new message, one after");
    assert_eq!(asked[1].len(), 1);
    assert!(asked[1][0].contains("keep the log to one page"));
    Ok(())
}

#[tokio::test]
async fn pair_the_model_refuses_is_asked_once_and_costs_no_other_answer() -> anyhow::Result<()> {
    let Some(world) = World::with_three_messages(Model {
        refuses: Some("the log belongs on a single page"),
        ..Model::default()
    })
    .await?
    else {
        return Ok(());
    };

    page(&world.state, 12).await?;
    settled(&world.state).await;
    let kept = world.answers_kept().await?;
    world.last_result_ages_by_two_days().await?;
    page(&world.state, 12).await?;
    settled(&world.state).await;
    let calls = world.model_calls().await;
    world.close().await?;

    assert_eq!(kept, (2, 1), "two pairs, one with an answer");
    assert_eq!(calls, 1);
    Ok(())
}

#[tokio::test]
async fn answers_in_shadow_mode_are_kept_and_change_no_group() -> anyhow::Result<()> {
    let Some(world) = World::with_three_messages(Model::default()).await? else {
        return Ok(());
    };
    let mut settings = (*world.state.in_force.settings()).clone();
    settings
        .decisions_point_modes
        .insert("repeats_group".to_owned(), "shadow".to_owned());
    world.state.in_force.set_settings(settings);

    page(&world.state, 12).await?;
    settled(&world.state).await;
    let shown = page(&world.state, 12).await?;
    let kept = world.answers_kept().await?;
    world.close().await?;

    assert_eq!(kept, (2, 2));
    assert_eq!(shown["groups"], json!([]));
    Ok(())
}

#[tokio::test]
async fn result_of_another_version_is_renewed_at_once() -> anyhow::Result<()> {
    let Some(world) = World::with_three_messages(Model::default()).await? else {
        return Ok(());
    };
    page(&world.state, 12).await?;
    settled(&world.state).await;
    world.last_result_is_of_another_version().await?;

    let meanwhile = page(&world.state, 12).await?;
    settled(&world.state).await;
    let kept = world.kept_turns().await?;
    world.close().await?;

    assert_eq!(meanwhile["groups"][0]["n"], 3);
    assert_eq!(kept, Some(3));
    Ok(())
}
