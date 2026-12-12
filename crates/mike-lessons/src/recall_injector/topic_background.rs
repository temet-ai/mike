use sha2::{Digest, Sha256};
use tokio::time::Instant;
use uuid::Uuid;

use super::topic::{self, Mapping, NearMissContext, POLICY};
use super::topic_cache::{Cache, Completed, Key, Lookup, Stamp, Work};
use crate::llm::decisions::env::{DecisionEnv, tail_chars};
use crate::llm::decisions::point::Decider;
use crate::session_state::{actors, current};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub(super) struct Request<'a> {
    pub session: &'a str,
    pub text: &'a str,
    pub request_id: Option<i64>,
}

pub(super) fn lookup(
    env: &DecisionEnv,
    persist: &PersistHandle,
    project: i64,
    missing: &[String],
    request: Request<'_>,
) -> Vec<Mapping> {
    let Some(decider) = env.decider(topic::POINT) else {
        return Vec::new();
    };
    let Ok(session) = Uuid::parse_str(request.session) else {
        return Vec::new();
    };
    let mut missing: Vec<_> = missing.iter().take(topic::MAX_TYPED).cloned().collect();
    missing.sort();
    missing.dedup();
    if missing.is_empty() {
        return Vec::new();
    }
    let text = tail_chars(request.text, topic::CONTEXT_CHARS);
    let key = key(session, project, &missing, &text, &decider);
    let cache = persist.memo::<Cache>();
    match cache.lookup(key.clone(), stamp(persist), Instant::now()) {
        Lookup::Ready(mappings) => mappings,
        Lookup::Pending => Vec::new(),
        Lookup::Start(work) => {
            let persist = persist.clone();
            let request_id = request.request_id;
            tokio::spawn(async move {
                Job {
                    key,
                    missing,
                    text,
                    request_id,
                }
                .run(&persist, &decider, work)
                .await;
            });
            Vec::new()
        }
    }
}

fn key(session: Uuid, project: i64, missing: &[String], text: &str, decider: &Decider) -> Key {
    let input = serde_json::json!({
        "topics": missing, "context": text, "rubric": topic::QUESTION_SET,
        "threshold": topic::MIN_MAP, "model": decider.model(), "applies": decider.applies(),
    });
    Key {
        session,
        project,
        context: current::current(&session.to_string()).map_or(0, |row| row.id),
        input: hex::encode(Sha256::digest(input.to_string().as_bytes())),
    }
}

fn stamp(persist: &PersistHandle) -> Stamp {
    persist.feed_memos.fed_feed().map(|feed| {
        (
            feed.epoch(),
            feed.generations(
                &[],
                &[RowChangedTable::ChangeGenerations],
                &["lessons".to_owned()],
            ),
        )
    })
}

struct Job {
    key: Key,
    missing: Vec<String>,
    text: String,
    request_id: Option<i64>,
}

impl Job {
    async fn run(self, persist: &PersistHandle, decider: &Decider, work: Work) {
        let Self {
            key,
            missing,
            text,
            request_id,
        } = self;
        let Ok(Some(session_id)) = persist
            .resolve_session_db_id(&key.session.to_string())
            .await
        else {
            return;
        };
        if !same_subject(persist, &key).await {
            return;
        }
        if !actors::calls::decide_current(persist, &POLICY, session_id)
            .await
            .acts()
        {
            return;
        }
        let Ok(generation) = persist.lessons().topic_catalog_generation().await else {
            return;
        };
        let mut catalog = match &work.previous {
            Some(previous) if previous.generation == generation => previous.catalog.clone(),
            _ => match persist.lessons().project_topics(key.project).await {
                Ok(catalog) => catalog,
                Err(_) => return,
            },
        };
        catalog.truncate(topic::MAX_CATALOG);
        let Ok(current_generation) = persist.lessons().topic_catalog_generation().await else {
            return;
        };
        if current_generation != generation {
            work.invalidate();
            return;
        }
        let mappings = match &work.previous {
            Some(previous) if previous.catalog == catalog => previous.mappings.clone(),
            _ if catalog.is_empty() => Vec::new(),
            _ => {
                let context = NearMissContext {
                    text: &text,
                    request_id,
                    session_id: Some(session_id),
                };
                let Some(mappings) = topic::map_catalog(
                    &decider.clone().with_policy(&POLICY),
                    key.project,
                    &missing,
                    &catalog,
                    context,
                )
                .await
                else {
                    return;
                };
                mappings
            }
        };
        let Ok(current_generation) = persist.lessons().topic_catalog_generation().await else {
            return;
        };
        if current_generation != generation || !same_subject(persist, &key).await {
            work.invalidate();
            return;
        }
        work.complete(Completed {
            catalog,
            generation,
            mappings,
        });
    }
}

async fn same_subject(persist: &PersistHandle, key: &Key) -> bool {
    if current::current(&key.session.to_string()).map_or(0, |row| row.id) != key.context {
        return false;
    }
    persist
        .session_projects_of(&[key.session])
        .await
        .ok()
        .is_some_and(|rows| {
            rows.into_iter().any(|(session, place)| {
                session == key.session && place.is_some_and(|place| place.project_id == key.project)
            })
        })
}

#[cfg(test)]
#[path = "topic_background_tests.rs"]
mod tests;
