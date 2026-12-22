use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::collections::BTreeSet;
use std::time::Duration;

use uuid::Uuid;

use super::held::find;
use super::origin::{heading_block_ids, tether_line_ids};
use super::standing_file::standing_file_ids;
use crate::lesson_cache::Choice;
use crate::memory_keeper::block::KEEPER_MARKER_OPEN;
use crate::recall_injector::client_topics::{SINGULAR_LINE, topics_of};
use crate::state::AppState;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::{
    CarriedCard, Placement, SuppliedLesson, SuppliedTopic,
};

const CARD_HASH_CHARS: usize = 12;
const CARD_RECORD_RETRY: Duration = Duration::from_secs(2);

pub use crate::lesson_cache::scores::{chosen_choice, chosen_score, remember_scores};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SupplyEvidence {
    pub lessons: Vec<SuppliedLesson>,
    pub cards: Vec<CarriedCard>,
    pub topics: Vec<SuppliedTopic>,
}

pub fn read_evidence(
    session: &str,
    original: &[u8],
    sent: &[u8],
    proxy_lessons: &[i64],
) -> SupplyEvidence {
    let mut lessons = Vec::new();
    let routes = [
        ("proxy", proxy_lessons.to_vec()),
        ("mod", heading_block_ids(original)),
        ("tether", tether_line_ids(original)),
    ];
    for (route, ids) in routes {
        for lesson_id in ids {
            if lessons
                .iter()
                .any(|l: &SuppliedLesson| l.lesson_id == lesson_id)
            {
                continue;
            }
            lessons.push(SuppliedLesson {
                lesson_id,
                route,
                score: chosen_score(session, lesson_id),
                choice: chosen_choice(session, lesson_id),
            });
        }
    }
    let carried = card_hashes(original);
    let mut cards: Vec<CarriedCard> = carried
        .iter()
        .map(|hash| CarriedCard {
            hash: hash.clone(),
            added_by_proxy: false,
        })
        .collect();
    cards.extend(
        card_hashes(sent)
            .into_iter()
            .filter(|hash| !carried.contains(hash))
            .map(|hash| CarriedCard {
                hash,
                added_by_proxy: true,
            }),
    );
    SupplyEvidence {
        lessons,
        cards,
        topics: Vec::new(),
    }
}

pub fn read_topics(
    original: &[u8],
    known_topics: &BTreeSet<String>,
    proxy_topics: &[String],
) -> Vec<SuppliedTopic> {
    let mut topics: Vec<SuppliedTopic> = proxy_topics
        .iter()
        .map(|topic| SuppliedTopic {
            topic: topic.clone(),
            route: "proxy",
            text: format!("{SINGULAR_LINE}{topic}."),
        })
        .collect();
    topics.extend(
        topics_of(original, known_topics)
            .into_iter()
            .map(|carried| SuppliedTopic {
                topic: carried.topic,
                route: carried.route.as_str(),
                text: carried.text,
            }),
    );
    topics
}

pub fn card_hashes(body: &[u8]) -> Vec<String> {
    let marker = KEEPER_MARKER_OPEN.as_bytes();
    let mut hashes = Vec::new();
    let mut from = 0;
    while let Some(offset) = find(body.get(from..).unwrap_or_default(), marker) {
        let start = from + offset + marker.len();
        from = start;
        let Some(hash) = card_hash_at(body, start) else {
            continue;
        };
        if !hashes.contains(&hash) {
            hashes.push(hash);
        }
    }
    hashes
}

fn card_hash_at(body: &[u8], start: usize) -> Option<String> {
    let end = start + CARD_HASH_CHARS;
    let hash = body.get(start..end)?;
    if body.get(end) != Some(&b']') || !hash.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    std::str::from_utf8(hash).ok().map(str::to_owned)
}

pub use crate::state::lesson_hooks::SupplyCapture;

pub fn spawn_supply_records(state: &AppState, capture: SupplyCapture<'_>) {
    let (Some(persist), Ok(session)) = (&state.persist, Uuid::parse_str(capture.session_id)) else {
        return;
    };
    let snapshot = state.lesson_cache.load();
    let known = super::select::known_topics(&snapshot, capture.project_id);
    let mut evidence = read_evidence(
        capture.session_id,
        capture.original,
        capture.sent,
        capture.proxy_lessons,
    );
    evidence.topics = read_topics(capture.original, &known, capture.proxy_topics);
    spawn_standing_seen(
        state,
        persist,
        (capture.request_id, session),
        capture.original,
    );
    if evidence.lessons.is_empty() && evidence.cards.is_empty() && evidence.topics.is_empty() {
        return;
    }
    let held: Vec<String> = evidence.topics.iter().map(|t| t.topic.clone()).collect();
    snapshot
        .relevance
        .holdings()
        .hold_topics(capture.session_id, &held);
    let placement = Placement {
        starts_context: capture.starts_context,
        continues: capture.continues,
    };
    let persist = persist.clone();
    let key = capture.request_id;
    let session_id = capture.session_id.to_owned();
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        let evidence = scored_after_prime(&session_id, evidence).await;
        persist
            .when_request_row(
                key,
                Box::new(move |persist, request_id| {
                    Box::pin(async move {
                        record_evidence(&persist, (request_id, session), &evidence, placement)
                            .await;
                    })
                }),
            )
            .await;
    });
}

fn spawn_standing_seen(
    state: &AppState,
    persist: &PersistHandle,
    (key, session): (RequestId, Uuid),
    original: &[u8],
) {
    let standing = standing_file_ids(original);
    if standing.is_empty() {
        return;
    }
    let persist = persist.clone();
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        persist
            .when_request_row(
                key,
                Box::new(move |persist, request_id| {
                    Box::pin(record_standing_seen(persist, request_id, session, standing))
                }),
            )
            .await;
    });
}

async fn record_standing_seen(
    persist: PersistHandle,
    request_id: i64,
    session: Uuid,
    standing: Vec<i64>,
) {
    let written = persist
        .lessons()
        .record_standing_seen(request_id, session, &standing)
        .await;
    if let Err(error) = written {
        tracing::warn!(request_id, %error, "standing lessons seen not recorded");
    }
}

async fn scored_after_prime(session: &str, mut evidence: SupplyEvidence) -> SupplyEvidence {
    let primed =
        crate::state_store::prime_session(session, crate::state_store::WORKER_READ_BUDGET).await;
    if primed.known() {
        for lesson in &mut evidence.lessons {
            lesson.score = lesson
                .score
                .or_else(|| chosen_score(session, lesson.lesson_id));
            lesson.choice = lesson
                .choice
                .or_else(|| chosen_choice(session, lesson.lesson_id))
                .or(Some(Choice::TEXT));
        }
    }
    evidence
}

pub async fn record_evidence(
    persist: &PersistHandle,
    (request_id, session): (i64, Uuid),
    evidence: &SupplyEvidence,
    placement: Placement,
) {
    record_lessons(persist, (request_id, session), &evidence.lessons, placement).await;
    record_topics(persist, (request_id, session), &evidence.topics, placement).await;
    let (proxy, client): (Vec<CarriedCard>, Vec<CarriedCard>) = evidence
        .cards
        .iter()
        .cloned()
        .partition(|card| card.added_by_proxy);
    retry_cards(persist, request_id, session, &client).await;
    record_proxy_cards(persist, request_id, session, &proxy).await;
}

async fn record_lessons(
    persist: &PersistHandle,
    (request_id, session): (i64, Uuid),
    lessons: &[SuppliedLesson],
    placement: Placement,
) {
    let written = persist
        .lessons()
        .record_supplied_lessons(request_id, session, lessons, placement)
        .await;
    if let Err(error) = written {
        tracing::warn!(request_id, %error, "supplied lessons not recorded");
    }
}

async fn record_topics(
    persist: &PersistHandle,
    (request_id, session): (i64, Uuid),
    topics: &[SuppliedTopic],
    placement: Placement,
) {
    let written = persist
        .lessons()
        .record_supplied_topics(request_id, session, topics, placement)
        .await;
    if let Err(error) = written {
        tracing::warn!(request_id, %error, "supplied topics not recorded");
    }
}

async fn record_proxy_cards(
    persist: &PersistHandle,
    request_id: i64,
    session: Uuid,
    cards: &[CarriedCard],
) {
    let written = persist
        .lessons()
        .record_supplied_cards(request_id, session, cards)
        .await;
    match written {
        Ok(rows) if (rows as usize) < cards.len() => {
            tokio::time::sleep(CARD_RECORD_RETRY).await;
            retry_cards(persist, request_id, session, cards).await;
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(request_id, %error, "proxy cards not recorded"),
    }
}

async fn retry_cards(
    persist: &PersistHandle,
    request_id: i64,
    session: Uuid,
    cards: &[CarriedCard],
) {
    let written = persist
        .lessons()
        .record_supplied_cards(request_id, session, cards)
        .await;
    if let Err(error) = written {
        tracing::warn!(request_id, %error, "supplied cards not recorded");
    }
}

#[cfg(test)]
#[path = "supplied_tests.rs"]
pub mod supplied_tests;
