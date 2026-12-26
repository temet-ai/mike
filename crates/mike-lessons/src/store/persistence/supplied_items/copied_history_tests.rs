use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use serde_json::{Value, json};
use uuid::Uuid;

use super::Placement;
use super::tests::Fixture;
use crate::config::ProxyConfig;
use crate::lesson_cache::scores::remember_scores;
use crate::lesson_cache::supply_hold::{self, AskedBy, Item, K_TURNS, LessonNews, Standing};
use crate::lesson_cache::{InjectableLesson, LessonRoute};
use crate::lesson_delivery::origin::TETHER_LESSON_PREFIX;
use crate::lesson_delivery::supplied::{SupplyCapture, spawn_supply_records};
use crate::lesson_worker::LessonSnapshot;
use crate::state::AppState;
use crate::state_store::{prime_session, session_memos};
use crate::store::models::RequestId;
use crate::store::persistence::test_support::seed_session_turns;

const WHOLE: Placement = Placement {
    starts_context: false,
    continues: false,
};
const CONTINUES: Placement = Placement {
    starts_context: false,
    continues: true,
};

pub(super) async fn fork_of(f: &Fixture, turns: i64) -> anyhow::Result<(Uuid, Vec<i64>)> {
    let pool = f.handle.pool();
    let uuid = Uuid::new_v4();
    let project: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT $1, project_id, now(), now() FROM sessions.sessions WHERE session_uuid = $2
         RETURNING project_id",
    )
    .bind(uuid)
    .bind(f.session)
    .fetch_one(pool)
    .await?;
    seed_session_turns(pool, &uuid.to_string(), project, turns).await?;
    let mut requests: Vec<i64> = sqlx::query_scalar(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
          WHERE t.start_request_id = r.id AND s.session_uuid = $1
         RETURNING r.id",
    )
    .bind(uuid)
    .fetch_all(pool)
    .await?;
    requests.sort_unstable();
    Ok((uuid, requests))
}

pub(super) async fn one_turn(f: &Fixture, requests: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE requests.requests r SET operator_turn_id = first.operator_turn_id
           FROM requests.requests first
          WHERE first.id = ($1::bigint[])[1] AND r.id = ANY($1)",
    )
    .bind(requests)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

const PROJECT: i64 = 1;
const TOPIC_LINE: &str = "Project memory topic relevant here: ";

struct Session {
    uuid: Uuid,
    requests: Vec<i64>,
}

struct Capture {
    f: Fixture,
    state: AppState,
}

impl Capture {
    async fn boot() -> anyhow::Result<Self> {
        let f = Fixture::shared().await?;
        session_memos().install_source(Arc::new(f.handle.clone()));
        let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        state.persist = Some(f.handle.clone());
        let topics = LessonSnapshot::from_topic_fixtures(
            PROJECT,
            vec![
                ("a rule", Some("deploy"), true),
                ("a rule", Some("tests"), true),
            ],
        );
        state.lesson_cache.store(Arc::new(topics));
        Ok(Self { f, state })
    }

    async fn parent(&self) -> Session {
        prime_session(&self.f.session.to_string(), Duration::from_secs(5)).await;
        Session {
            uuid: self.f.session,
            requests: self.f.requests.clone(),
        }
    }

    async fn fork(&self) -> anyhow::Result<Session> {
        let (uuid, requests) = fork_of(&self.f, 4).await?;
        prime_session(&uuid.to_string(), Duration::from_secs(5)).await;
        Ok(Session { uuid, requests })
    }

    async fn carried(&self, session: &Session, at: usize, body: Value, placement: Placement) {
        let id = session.uuid.to_string();
        spawn_supply_records(
            &self.state,
            SupplyCapture {
                request_id: RequestId::from_raw(
                    u64::try_from(session.requests[at]).unwrap_or_default(),
                ),
                session_id: &id,
                original: &Bytes::from(body.to_string()),
                proxy_lessons: &[],
                proxy_topics: &[],
                proxy_cards: &[],
                project_id: Some(PROJECT),
                own_lane: true,
                starts_context: placement.starts_context,
                continues: placement.continues,
            },
        );
        self.state.tracker.close();
        self.state.tracker.wait().await;
    }

    async fn topics(&self, session: &Session) -> anyhow::Result<Vec<(i64, String)>> {
        Ok(sqlx::query_as(
            "SELECT i.request_id, i.topic FROM memory.supplied_items i
               JOIN sessions.sessions s ON s.id = i.session_id
              WHERE s.session_uuid = $1 AND i.item_kind = 'topic' ORDER BY i.id",
        )
        .bind(session.uuid)
        .fetch_all(self.f.handle.pool())
        .await?)
    }

    async fn recorded(&self, session: &Session) -> anyhow::Result<Vec<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT i.request_id, i.lesson_id FROM memory.supplied_items i
               JOIN sessions.sessions s ON s.id = i.session_id
              WHERE s.session_uuid = $1 AND i.item_kind = 'lesson'
              ORDER BY i.request_id, i.lesson_id",
        )
        .bind(session.uuid)
        .fetch_all(self.f.handle.pool())
        .await?)
    }
}

fn mike_offers(session: &Session, lesson: i64) {
    let session = session.uuid.to_string();
    let chosen = InjectableLesson {
        id: lesson,
        kind: "correction".to_owned(),
        text: "a rule".to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: None,
        situational: false,
    };
    remember_scores(&session, &[(&chosen, 0.8)]);
    supply_hold::note_lessons(&session, &[(lesson, 1)], LessonNews::Offered);
}

fn hold_ends(session: &Session, lesson: i64) {
    let session = session.uuid.to_string();
    supply_hold::note_lessons(&session, &[(lesson, 1)], LessonNews::Seen);
    for prompt in 0..=K_TURNS {
        supply_hold::asked(&session, AskedBy::ForPrompt, &format!("prompt {prompt}"));
        supply_hold::sent(
            &session,
            &format!("id {prompt}"),
            &format!("prompt {prompt}"),
        );
    }
    let standing = supply_hold::supplies(&session).standing(Item::Lesson(lesson), |_| false);
    assert!(matches!(standing, Standing::Faded(_)), "{standing:?}");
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

fn whole(messages: &[Value]) -> Value {
    json!({"thread": {"type": "create"}, "messages": messages})
}

fn continued(messages: &[Value]) -> Value {
    json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": messages
    })
}

fn forked(copied: &[i64]) -> Value {
    whole(&[
        said("user", "load the context and stop"),
        lines(copied),
        said("assistant", "READY"),
        said("user", "your task"),
    ])
}

#[tokio::test]
async fn forked_session_records_no_lesson_of_its_copied_history_and_one_mike_sends_it()
-> anyhow::Result<()> {
    let c = Capture::boot().await?;
    let [first, second] = c.f.lessons[..] else {
        anyhow::bail!("two lessons are seeded");
    };
    let parent = c.parent().await;
    mike_offers(&parent, first);
    mike_offers(&parent, second);
    let prompt = whole(&[
        said("user", "load the context and stop"),
        lines(&[first, second]),
    ]);
    c.carried(&parent, 0, prompt, WHOLE).await;
    let supplied = [(parent.requests[0], first), (parent.requests[0], second)];
    assert_eq!(c.recorded(&parent).await?, supplied);

    let fork = c.fork().await?;
    c.carried(&fork, 0, forked(&[first, second]), WHOLE).await;
    assert_eq!(
        c.recorded(&fork).await?,
        [],
        "the lines are its parent's, and mike sent it none"
    );

    mike_offers(&fork, first);
    let sent = continued(&[said("user", "go on"), lines(&[first])]);
    c.carried(&fork, 1, sent, CONTINUES).await;
    assert_eq!(c.recorded(&fork).await?, [(fork.requests[1], first)]);
    assert_eq!(c.recorded(&parent).await?, supplied);
    Ok(())
}

#[tokio::test]
async fn fork_of_a_session_that_never_answered_records_none_of_its_parents_lessons()
-> anyhow::Result<()> {
    let c = Capture::boot().await?;
    let fork = c.fork().await?;
    let body = whole(&[
        said("user", "the parent's prompt, interrupted"),
        lines(&c.f.lessons),
        said("user", "your task"),
    ]);
    c.carried(&fork, 0, body, WHOLE).await;
    assert_eq!(c.recorded(&fork).await?, []);
    Ok(())
}

#[tokio::test]
async fn second_request_of_a_turn_with_the_same_lines_records_none_and_a_later_supply_does()
-> anyhow::Result<()> {
    let c = Capture::boot().await?;
    let lesson = c.f.lessons[0];
    let fork = c.fork().await?;
    one_turn(&c.f, &fork.requests[..3]).await?;
    mike_offers(&fork, lesson);
    c.carried(&fork, 0, forked(&[lesson]), WHOLE).await;
    let sent = continued(&[said("user", "a tool result"), lines(&[lesson])]);
    c.carried(&fork, 1, sent.clone(), CONTINUES).await;
    let once = (fork.requests[1], lesson);
    assert_eq!(
        c.recorded(&fork).await?,
        [once],
        "the first request had the line in its copied history, the second got it from mike"
    );
    c.carried(&fork, 2, sent.clone(), CONTINUES).await;
    assert_eq!(
        c.recorded(&fork).await?,
        [once],
        "the same lines sent again in the turn are the same supply"
    );

    hold_ends(&fork, lesson);
    mike_offers(&fork, lesson);
    c.carried(&fork, 3, sent, CONTINUES).await;
    assert_eq!(
        c.recorded(&fork).await?,
        [once, (fork.requests[3], lesson)],
        "a supply after the hold ended is a new one"
    );
    Ok(())
}

#[tokio::test]
async fn forked_session_holds_the_topics_of_its_copied_history_and_records_what_it_is_sent()
-> anyhow::Result<()> {
    let c = Capture::boot().await?;
    let fork = c.fork().await?;
    one_turn(&c.f, &fork.requests[..2]).await?;
    let topic = |name: &str| said("system", &format!("{TOPIC_LINE}{name}."));
    let body = whole(&[
        said("user", "load the context and stop"),
        topic("deploy"),
        said("assistant", "READY"),
        said("user", "your task"),
        topic("tests"),
    ]);
    c.carried(&fork, 0, body, WHOLE).await;
    let supplied = [(fork.requests[0], "tests".to_owned())];
    assert_eq!(c.topics(&fork).await?, supplied);
    let snapshot = c.state.lesson_cache.load();
    let (holdings, id) = (snapshot.relevance.holdings(), fork.uuid.to_string());
    assert!(holdings.holds_topic(&id, "deploy") && holdings.holds_topic(&id, "tests"));

    let again = continued(&[said("user", "a tool result"), topic("tests")]);
    c.carried(&fork, 1, again, CONTINUES).await;
    assert_eq!(
        c.topics(&fork).await?,
        supplied,
        "a second request of the turn carries the same supply"
    );
    Ok(())
}
