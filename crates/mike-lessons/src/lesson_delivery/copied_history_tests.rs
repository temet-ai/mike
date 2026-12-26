use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::supply_calls_tests::{PROJECT_ID, ask, interactive, route_on};
use crate::api::test_support::BlockedModel;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::supply_hold::{self, K_TURNS};
use crate::lesson_cache::{InjectableLesson, LessonAudience, LessonRoute, LessonSnapshot};
use crate::lesson_delivery::LESSONS_HEADING;
use crate::lesson_delivery::copied_history;
use crate::lesson_delivery::origin::TETHER_LESSON_PREFIX;
use crate::lesson_delivery::supplied::{SupplyCapture, spawn_supply_records};
use crate::llm::OpenRouterClient;
use crate::pipeline::StageBody;
use crate::pipeline::held::{self, BindOutcome};
use crate::reminders::supply_floor;
use crate::reminders::supply_floor::rows_tests::reply;
use crate::state::AppState;
use crate::state_store::{WORKER_READ_BUDGET, prime_session};
use crate::store::models::RequestId;
use crate::store::persistence::supplied_items::tests::Fixture;
use mike_base::session_state::contexts::{ClientCause, ClientEvent};
use mike_base::session_state::current;
use mike_features::reminders::stage_test_support::{StageCtxFixture, make_ctx};

const TEXTS: [&str; 3] = [
    "run make fmt before committing",
    "name the toggle by what it does",
    "quote paths that hold spaces",
];
const MATCHES_TWO: &str = "make fmt toggle";
const MATCHES_ALL: &str = "make fmt toggle quote paths";

struct World {
    f: Fixture,
    state: AppState,
    lessons: [i64; 3],
}

fn snapshot(ids: &[i64]) -> LessonSnapshot {
    let lesson = |(id, text): (&i64, &str)| InjectableLesson {
        id: *id,
        kind: "correction".to_owned(),
        text: text.to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: Some(LessonAudience::Any),
        situational: false,
    };
    LessonSnapshot {
        by_project: HashMap::from([(PROJECT_ID, ids.iter().zip(TEXTS).map(lesson).collect())]),
        ..Default::default()
    }
}

impl World {
    async fn boot() -> anyhow::Result<Self> {
        Self::on(Fixture::shared().await?).await
    }

    async fn on(f: Fixture) -> anyhow::Result<Self> {
        let third: i64 = sqlx::query_scalar(
            "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
             SELECT project_id, kind_id, $2, stage_id FROM memory.lessons WHERE id = $1
             RETURNING id",
        )
        .bind(f.lessons[0])
        .bind(TEXTS[2])
        .fetch_one(f.handle.pool())
        .await?;
        let lessons = [f.lessons[0], f.lessons[1], third];
        let state = route_on(&f, snapshot(&lessons)).await?;
        Ok(Self { f, state, lessons })
    }

    fn copied(&self) -> [i64; 2] {
        [self.lessons[0], self.lessons[1]]
    }

    async fn asks(&self, session: Uuid, prompt: &str) -> anyhow::Result<Vec<i64>> {
        let primed = prime_session(&session.to_string(), WORKER_READ_BUDGET).await;
        anyhow::ensure!(primed.known(), "the session's state did not load");
        let mut given = ask(&self.state, session, prompt).await?;
        given.sort_unstable();
        Ok(given)
    }

    fn new_session(&self) -> Uuid {
        let session = Uuid::new_v4();
        self.state
            .session_places
            .set(session.to_string(), PROJECT_ID);
        session
    }

    async fn parent_with_two_lessons(&self) -> anyhow::Result<Uuid> {
        let parent = self.new_session();
        assert_eq!(self.asks(parent, MATCHES_TWO).await?, self.copied());
        Ok(parent)
    }

    async fn launched_as_a_fork_of(&self, parent: Uuid) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO launch.launches (session_uuid, backend, folder, claude_args, created_at)
             VALUES ($1, 'none', '/srv/project', $2, $3)",
        )
        .bind(self.f.session)
        .bind(json!(["--resume", parent, "--fork-session"]))
        .bind(Utc::now())
        .execute(self.f.handle.pool())
        .await?;
        sqlx::query(
            "INSERT INTO state.session_contexts (session_id, began_at, cause, reported_by)
             SELECT id, $2, 'first', 'first_sight' FROM sessions.sessions WHERE session_uuid = $1",
        )
        .bind(self.f.session)
        .bind(Utc::now())
        .execute(self.f.handle.pool())
        .await?;
        Ok(())
    }

    async fn history_is_looked_up(&self) -> anyhow::Result<()> {
        if let Some(lookup) = copied_history::look_up(&self.state, self.f.session) {
            lookup.await?;
        }
        Ok(())
    }

    fn sends(&self, own_lane: bool, messages: &[Value]) {
        self.captures(&whole(messages), own_lane, BindOutcome::default());
    }

    async fn sends_after_a_compaction(&self, messages: &[Value]) -> anyhow::Result<()> {
        let body = whole(messages);
        let session = self.f.session.to_string();
        let toggles = self.state.resolve_session_toggles(&session);
        let (snapshot, filters) = (self.state.lesson_cache.load(), FilterConfig::default());
        let ctx = make_ctx(StageCtxFixture {
            state: &self.state,
            session_toggles: &toggles,
            filter_cfg: &filters,
            lesson_snapshot: &snapshot,
            turn_origin: &TurnOrigin::Primary,
            session_id: &session,
            cwd: "/srv/project",
            project_id: Some(PROJECT_ID),
            is_tool_loop: false,
            subagent_persona: None,
        });
        held::begin(&ctx, &body).await;
        let mut stage_body = StageBody::new(body.clone(), "sha".to_owned());
        let pending = held::observe(&ctx, &mut stage_body);
        let pending = pending.ok_or_else(|| anyhow::anyhow!("the main lane is observed"))?;
        let bound = pending.bind(&self.state, self.first_request());
        anyhow::ensure!(bound.starts_context, "the body opens with a new summary");
        self.captures(&body, true, bound);
        Ok(())
    }

    fn first_request(&self) -> RequestId {
        RequestId::from_raw(u64::try_from(self.f.requests[0]).unwrap_or_default())
    }

    fn captures(&self, body: &Bytes, own_lane: bool, bound: BindOutcome) {
        let session = self.f.session.to_string();
        spawn_supply_records(
            &self.state,
            SupplyCapture {
                request_id: self.first_request(),
                session_id: &session,
                original: body,
                proxy_lessons: &[],
                proxy_topics: &[],
                proxy_cards: &[],
                project_id: None,
                own_lane,
                starts_context: bound.starts_context,
                continues: bound.continues,
            },
        );
    }

    async fn recorded(&self) -> anyhow::Result<Vec<i64>> {
        self.state.tracker.close();
        self.state.tracker.wait().await;
        Ok(sqlx::query_scalar(
            "SELECT i.lesson_id FROM memory.supplied_items i
               JOIN sessions.sessions s ON s.id = i.session_id
              WHERE s.session_uuid = $1 AND i.item_kind = 'lesson' ORDER BY i.lesson_id",
        )
        .bind(self.f.session)
        .fetch_all(self.f.handle.pool())
        .await?)
    }
}

fn whole(messages: &[Value]) -> Bytes {
    let body = json!({"thread": {"type": "create"}, "messages": messages});
    Bytes::from(body.to_string())
}

fn said(role: &str, text: &str) -> Value {
    json!({"role": role, "content": [{"type": "text", "text": text}]})
}

impl World {
    fn lines(&self, lessons: &[i64]) -> Value {
        let texts: HashMap<i64, &str> = self.lessons.into_iter().zip(TEXTS).collect();
        let lines: Vec<String> = lessons.iter().map(|id| line(*id, texts[id])).collect();
        said("system", &lines.join("\n\n"))
    }
}

fn line(lesson: i64, text: &str) -> String {
    format!("{TETHER_LESSON_PREFIX}[lesson:{lesson}] [correction]: {text}")
}

#[tokio::test]
async fn fork_is_not_sent_the_lessons_of_its_copied_history_until_their_hold_ends()
-> anyhow::Result<()> {
    let w = World::boot().await?;
    let parent = w.parent_with_two_lessons().await?;
    w.launched_as_a_fork_of(parent).await?;
    w.history_is_looked_up().await?;
    let fork = w.f.session;
    assert_eq!(
        w.asks(w.new_session(), MATCHES_ALL).await?,
        w.lessons,
        "a session that is no copy gets all three for this prompt"
    );

    assert_eq!(
        w.asks(fork, MATCHES_ALL).await?,
        [w.lessons[2]],
        "the two lines are in the history it was copied with"
    );
    for prompt in 2..=K_TURNS {
        let given = w.asks(fork, &format!("{MATCHES_ALL} {prompt}")).await?;
        assert!(given.is_empty(), "prompt {prompt}: {given:?}");
    }
    assert_eq!(
        w.asks(fork, MATCHES_TWO).await?,
        w.copied(),
        "the hold ends after as many prompts as that of a lesson mike sent"
    );
    Ok(())
}

#[tokio::test]
async fn fork_reads_the_hold_its_parent_left_in_the_database() -> anyhow::Result<()> {
    let w = World::boot().await?;
    let parent = Uuid::new_v4();
    let given = |id: i64| {
        let line = json!({
            "mark": {"number": 1, "text": null},
            "at": Utc::now(),
            "turn": 1,
            "times": 1
        });
        (format!("lesson:{id}"), line)
    };
    let items: serde_json::Map<String, Value> = w.copied().into_iter().map(given).collect();
    sqlx::query(
        "INSERT INTO state.session_memos (session_uuid, kind, subkey, value)
         VALUES ($1, 'supply_hold', '', $2)",
    )
    .bind(parent)
    .bind(json!({"turn": 1, "prompts": {}, "items": items}))
    .execute(w.f.handle.pool())
    .await?;
    w.launched_as_a_fork_of(parent).await?;
    w.history_is_looked_up().await?;
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, [w.lessons[2]]);
    Ok(())
}

#[tokio::test]
async fn fork_records_only_the_lesson_mike_sent_it() -> anyhow::Result<()> {
    let w = World::boot().await?;
    let parent = w.parent_with_two_lessons().await?;
    w.launched_as_a_fork_of(parent).await?;
    w.history_is_looked_up().await?;
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, [w.lessons[2]]);
    w.sends(
        true,
        &[
            said("user", "the parent's prompt, interrupted"),
            w.lines(&w.copied()),
            said("user", MATCHES_ALL),
            w.lines(&[w.lessons[2]]),
        ],
    );
    assert_eq!(w.recorded().await?, [w.lessons[2]]);
    Ok(())
}

#[tokio::test]
async fn fork_mike_did_not_launch_holds_the_lines_of_its_first_request() -> anyhow::Result<()> {
    let w = World::boot().await?;
    w.sends(
        true,
        &[
            said("user", "load the context"),
            w.lines(&w.copied()),
            said("assistant", "READY"),
            said("user", "your task"),
        ],
    );
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, [w.lessons[2]]);
    assert!(w.recorded().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn first_request_that_arrives_while_lessons_are_chosen_takes_its_lines_out()
-> anyhow::Result<()> {
    let mut w = World::boot().await?;
    let chances: Vec<(i64, f64)> = w.lessons.iter().map(|id| (*id, 0.9)).collect();
    let model = BlockedModel::start(200, reply(&chances)).await?;
    w.state.judge_llm = Some(OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(model.base.clone()),
        None,
    )?);
    w.state
        .steerer_openrouter_key
        .store(Arc::new(Some(secrecy::SecretString::new("sk-test".into()))));
    let mut toggles = (*w.state.in_force.toggles()).clone();
    toggles.decisions = true;
    w.state.in_force.set_toggles(toggles);
    anyhow::ensure!(w.state.decider(supply_floor::POINT).is_some());
    interactive(&w.f).await?;

    let arrives = async {
        model.started().await;
        w.sends(
            true,
            &[
                said("user", "load the context"),
                w.lines(&w.copied()),
                said("assistant", "READY"),
                said("user", MATCHES_ALL),
            ],
        );
        model.release();
    };
    let (given, ()) = tokio::join!(w.asks(w.f.session, MATCHES_ALL), arrives);
    assert_eq!(given?, [w.lessons[2]]);
    assert!(w.recorded().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn lessons_do_not_wait_for_a_slow_lookup_and_the_next_prompt_has_it() -> anyhow::Result<()> {
    let w = World::on(Fixture::boot().await?).await?;
    let parent = w.parent_with_two_lessons().await?;
    w.launched_as_a_fork_of(parent).await?;
    let fork = w.f.session.to_string();
    let mut slow = w.f.handle.pool().begin().await?;
    sqlx::query("LOCK TABLE launch.launches IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *slow)
        .await?;
    assert_eq!(
        w.asks(w.f.session, "quote paths").await?,
        [w.lessons[2]],
        "the lookup is not back, and the prompt has its lesson"
    );
    assert!(!supply_hold::history_is_read(&fork));
    slow.rollback().await?;
    w.state.tracker.close();
    w.state.tracker.wait().await;
    assert!(supply_hold::history_is_read(&fork));
    assert!(w.asks(w.f.session, MATCHES_TWO).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn parent_is_not_looked_up_while_lesson_delivery_is_off() -> anyhow::Result<()> {
    let w = World::boot().await?;
    let mut toggles = (*w.state.in_force.toggles()).clone();
    toggles.mod_lesson_delivery = false;
    w.state.in_force.set_toggles(toggles);
    assert!(w.asks(w.f.session, MATCHES_ALL).await?.is_empty());
    w.state.tracker.close();
    w.state.tracker.wait().await;
    assert!(!supply_hold::history_is_read(&w.f.session.to_string()));
    Ok(())
}

async fn given_at_the_first_prompt_after_a_compaction(w: &World) -> anyhow::Result<()> {
    let session = w.f.session;
    assert_eq!(w.asks(session, MATCHES_TWO).await?, w.copied());
    w.sends_after_a_compaction(&[
        said(
            "user",
            "This session is being continued from a previous conversation.",
        ),
        said("user", MATCHES_TWO),
        w.lines(&w.copied()),
    ])
    .await?;
    assert_eq!(w.recorded().await?, w.copied());
    for prompt in 1..=K_TURNS {
        let given = w.asks(session, &format!("{MATCHES_TWO} {prompt}")).await?;
        assert!(given.is_empty(), "{prompt} prompts later: {given:?}");
    }
    assert_eq!(
        w.asks(session, MATCHES_TWO).await?,
        w.copied(),
        "their hold has ended"
    );
    Ok(())
}

#[tokio::test]
async fn lesson_given_right_after_an_unreported_compaction_is_recorded_and_held_ten_prompts()
-> anyhow::Result<()> {
    given_at_the_first_prompt_after_a_compaction(&World::boot().await?).await
}

#[tokio::test]
async fn lesson_given_right_after_a_reported_compaction_is_recorded_and_held_ten_prompts()
-> anyhow::Result<()> {
    let w = World::boot().await?;
    let event = ClientEvent {
        event_id: Uuid::new_v4(),
        at: Utc::now(),
    };
    let reported =
        w.f.handle
            .record_client_context(w.f.session, ClientCause::Compacted, event)
            .await?;
    let context = reported.ok_or_else(|| anyhow::anyhow!("the report starts a context"))?;
    current::remember(&w.f.session.to_string(), context);
    given_at_the_first_prompt_after_a_compaction(&w).await
}

#[tokio::test]
async fn forked_subagent_does_not_fill_the_hold_of_its_main_session() -> anyhow::Result<()> {
    let w = World::boot().await?;
    w.sends(
        false,
        &[
            said("user", "load the context"),
            w.lines(&w.copied()),
            said("assistant", "READY"),
            said("user", "the subagent's task"),
        ],
    );
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, w.lessons);
    Ok(())
}

#[tokio::test]
async fn lesson_changed_since_it_was_copied_goes_out() -> anyhow::Result<()> {
    let w = World::boot().await?;
    let [by_mod, by_tether, unchanged] = w.lessons;
    let mut changed = snapshot(&w.lessons);
    for lesson in changed.by_project.values_mut().flatten() {
        lesson.revision = if lesson.id == unchanged { 1 } else { 2 };
    }
    w.state.lesson_cache.store(Arc::new(changed));
    let mod_lines = format!("{LESSONS_HEADING}\n[lesson:{by_mod} rev:1] [correction] make fmt");
    w.sends(
        true,
        &[
            said("user", "load the context"),
            said("system", &mod_lines),
            said("system", &line(by_tether, "name the toggle")),
            w.lines(&[unchanged]),
            said("assistant", "READY"),
            said("user", MATCHES_ALL),
        ],
    );
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, [by_mod, by_tether]);
    Ok(())
}
