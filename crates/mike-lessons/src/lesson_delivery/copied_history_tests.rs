use std::collections::HashMap;
use std::time::Duration;

use bytes::Bytes;
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::supply_calls_tests::{PROJECT_ID, ask, interactive, route_on};
use crate::api::test_support::BlockedModel;
use crate::lesson_cache::supply_hold::K_TURNS;
use crate::lesson_cache::{InjectableLesson, LessonAudience, LessonRoute, LessonSnapshot};
use crate::lesson_delivery::copied_history;
use crate::lesson_delivery::origin::TETHER_LESSON_PREFIX;
use crate::lesson_delivery::supplied::{SupplyCapture, spawn_supply_records};
use crate::llm::OpenRouterClient;
use crate::reminders::supply_floor;
use crate::reminders::supply_floor::rows_tests::reply;
use crate::state::AppState;
use crate::state_store::REQUEST_PRIME_BUDGET;
use crate::store::models::RequestId;
use crate::store::persistence::supplied_items::tests::Fixture;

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
        let f = Fixture::shared().await?;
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

    fn first_request(&self, messages: &[Value]) {
        let session = self.f.session.to_string();
        let body = json!({"thread": {"type": "create"}, "messages": messages});
        spawn_supply_records(
            &self.state,
            SupplyCapture {
                request_id: RequestId::from_raw(
                    u64::try_from(self.f.requests[0]).unwrap_or_default(),
                ),
                session_id: &session,
                original: &Bytes::from(body.to_string()),
                proxy_lessons: &[],
                proxy_topics: &[],
                proxy_cards: &[],
                project_id: None,
                starts_context: false,
                continues: false,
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

fn said(role: &str, text: &str) -> Value {
    json!({"role": role, "content": [{"type": "text", "text": text}]})
}

fn lines(lessons: &[i64]) -> Value {
    let lines: Vec<String> = lessons
        .iter()
        .map(|id| format!("{TETHER_LESSON_PREFIX}[lesson:{id}] [correction]: a rule"))
        .collect();
    said("system", &lines.join("\n\n"))
}

#[tokio::test]
async fn fork_is_not_sent_the_lessons_of_its_copied_history_until_their_hold_ends()
-> anyhow::Result<()> {
    let w = World::boot().await?;
    let parent = w.parent_with_two_lessons().await?;
    w.launched_as_a_fork_of(parent).await?;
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
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, [w.lessons[2]]);
    Ok(())
}

#[tokio::test]
async fn fork_records_only_the_lesson_mike_sent_it() -> anyhow::Result<()> {
    let w = World::boot().await?;
    let parent = w.parent_with_two_lessons().await?;
    w.launched_as_a_fork_of(parent).await?;
    assert_eq!(w.asks(w.f.session, MATCHES_ALL).await?, [w.lessons[2]]);
    w.first_request(&[
        said("user", "the parent's prompt, interrupted"),
        lines(&w.copied()),
        said("user", MATCHES_ALL),
        lines(&[w.lessons[2]]),
    ]);
    assert_eq!(w.recorded().await?, [w.lessons[2]]);
    Ok(())
}

#[tokio::test]
async fn fork_mike_did_not_launch_holds_the_lines_of_its_first_request() -> anyhow::Result<()> {
    let w = World::boot().await?;
    w.first_request(&[
        said("user", "load the context"),
        lines(&w.copied()),
        said("assistant", "READY"),
        said("user", "your task"),
    ]);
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
    let mut toggles = (*w.state.in_force.toggles()).clone();
    toggles.decisions = true;
    w.state.in_force.set_toggles(toggles);
    anyhow::ensure!(w.state.decider(supply_floor::POINT).is_some());
    interactive(&w.f).await?;

    let arrives = async {
        model.started().await;
        w.first_request(&[
            said("user", "load the context"),
            lines(&w.copied()),
            said("assistant", "READY"),
            said("user", MATCHES_ALL),
        ]);
        model.release();
    };
    let (given, ()) = tokio::join!(w.asks(w.f.session, MATCHES_ALL), arrives);
    assert_eq!(given?, [w.lessons[2]]);
    assert!(w.recorded().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn copied_history_that_does_not_load_ends_within_the_routes_read_limit() -> anyhow::Result<()>
{
    let f = Fixture::shared().await?;
    let persist = f._db.persist().await?;
    let mut taken = Vec::new();
    for _ in 0..persist.pool().options().get_max_connections() {
        taken.push(persist.pool().acquire().await?);
    }
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let read = copied_history::read(Some(&persist), f.session).await;
    assert!(started.elapsed() <= REQUEST_PRIME_BUDGET + Duration::from_millis(1));
    assert!(read.is_none(), "not known is not the same as none");
    assert!(!copied_history::begin(&f.session.to_string(), read));
    Ok(())
}
