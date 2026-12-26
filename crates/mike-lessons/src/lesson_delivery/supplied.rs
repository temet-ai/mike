use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::collections::BTreeSet;
use std::time::Duration;

use uuid::Uuid;

use super::copied_history;
use super::held::find;
use super::new_messages::new_messages;
use super::origin::{LessonLine, heading_block_lines, mod_lesson_ids, tether_lines};
use super::standing_file::standing_file_ids;
use crate::lesson_cache::assignment::{SentBy, take};
use crate::lesson_cache::supply_hold::{self, Supplies, supplies};
use crate::lesson_cache::{Choice, LessonSnapshot};
use crate::memory_keeper::block::KEEPER_MARKER_OPEN;
use crate::recall_injector::client_topics::{SINGULAR_LINE, topics_of};
use crate::recall_injector::topic_line::topic_of;
use crate::state::AppState;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::{
    AsSent, CarriedCard, Inserted, Placement, SuppliedLesson, SuppliedTopic,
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
    (proxy_lessons, proxy_cards): (&[i64], &[String]),
) -> SupplyEvidence {
    let known = supplies(session);
    let new = new_messages(original);
    let mut lessons = Vec::new();
    let from_client = |lines: Vec<LessonLine>| -> Vec<(i64, Option<AsSent>)> {
        lines
            .iter()
            .map(|line| (line.lesson_id(), line.as_sent()))
            .collect()
    };
    let by_the_proxy: Vec<(i64, Option<AsSent>)> =
        proxy_lessons.iter().map(|id| (*id, None)).collect();
    let routes = [
        ("proxy", by_the_proxy),
        ("mod", from_client(heading_block_lines(&new))),
        ("tether", from_client(tether_lines(&new))),
    ];
    for (route, found) in routes {
        for (lesson_id, as_sent) in found {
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
                supplies: known.lesson_supplies(lesson_id),
                sent_by: SentBy::NoDecision,
                as_sent,
            });
        }
    }
    let mut cards: Vec<CarriedCard> = card_copies(original)
        .into_iter()
        .map(|(hash, copies)| CarriedCard {
            hash,
            copies,
            added_by_proxy: false,
        })
        .collect();
    cards.extend(proxy_cards.iter().map(|hash| CarriedCard {
        hash: hash.clone(),
        copies: 1,
        added_by_proxy: true,
    }));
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
        .map(|entry| SuppliedTopic {
            topic: topic_of(entry).to_owned(),
            route: "proxy",
            text: format!("{SINGULAR_LINE}{entry}."),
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

pub fn card_copies(body: &[u8]) -> Vec<(String, i32)> {
    let marker = KEEPER_MARKER_OPEN.as_bytes();
    let mut found: Vec<(String, i32)> = Vec::new();
    let mut from = 0;
    while let Some(offset) = find(body.get(from..).unwrap_or_default(), marker) {
        let start = from + offset + marker.len();
        from = start;
        let Some(hash) = card_hash_at(body, start) else {
            continue;
        };
        match found.iter_mut().find(|(known, _)| *known == hash) {
            Some((_, copies)) => *copies += 1,
            None => found.push((hash, 1)),
        }
    }
    found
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
    if capture.own_lane {
        keep_lines_of_a_new_context(capture.session_id, capture.original);
        copied_history::note_first_request(state, &snapshot, capture.session_id, capture.original);
    }
    let known = super::select::known_topics(&snapshot, capture.project_id);
    let mut evidence = read_evidence(
        capture.session_id,
        capture.original,
        (capture.proxy_lessons, capture.proxy_cards),
    );
    say_what_the_proxy_sent(&snapshot, capture.project_id, &mut evidence);
    evidence.topics = read_topics(
        &new_messages(capture.original),
        &known,
        capture.proxy_topics,
    );
    let in_the_body: Vec<String> = read_topics(capture.original, &known, capture.proxy_topics)
        .into_iter()
        .map(|topic| topic.topic)
        .collect();
    if capture.own_lane {
        let holdings = snapshot.relevance.holdings();
        holdings.hold_topics(capture.session_id, &in_the_body);
    }
    spawn_standing_seen(
        state,
        persist,
        (capture.request_id, session),
        capture.original,
    );
    if evidence.lessons.is_empty() && evidence.cards.is_empty() && evidence.topics.is_empty() {
        return;
    }
    let placement = Placement {
        starts_context: capture.starts_context,
        continues: capture.continues,
    };
    let persist = persist.clone();
    let key = capture.request_id;
    let session_id = capture.session_id.to_owned();
    let own_lane = capture.own_lane;
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        let mut evidence = scored_after_prime(&session_id, evidence).await;
        take_assignments(&session_id, own_lane, &mut evidence);
        persist
            .when_request_row(
                key,
                Box::new(move |persist, request_id| {
                    Box::pin(async move {
                        let inserted =
                            record_evidence(&persist, (request_id, session), &evidence, placement)
                                .await;
                        if own_lane {
                            confirm_delivery(&persist, session, inserted).await;
                        }
                    })
                }),
            )
            .await;
    });
}

fn keep_lines_of_a_new_context(session: &str, original: &[u8]) {
    if supply_hold::has_forgotten_lessons(session) {
        supply_hold::keep_lessons(session, &mod_lesson_ids(original));
    }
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
        let known = supplies(session);
        for lesson in &mut evidence.lessons {
            lesson.score = lesson
                .score
                .or_else(|| chosen_score(session, lesson.lesson_id));
            lesson.choice = lesson
                .choice
                .or_else(|| chosen_choice(session, lesson.lesson_id))
                .or_else(|| (!came_at_a_step(lesson)).then_some(Choice::TEXT));
            lesson.supplies = lesson
                .supplies
                .or_else(|| known.lesson_supplies(lesson.lesson_id));
        }
        evidence.lessons.retain(|lesson| {
            was_chosen_for_the_session(lesson) && !is_a_copied_line(&known, lesson)
        });
    }
    evidence
}

fn came_at_a_step(lesson: &SuppliedLesson) -> bool {
    lesson.as_sent.as_ref().is_some_and(|sent| sent.at_step)
}

fn say_what_the_proxy_sent(
    snapshot: &LessonSnapshot,
    project_id: Option<i64>,
    evidence: &mut SupplyEvidence,
) {
    let lessons = evidence.lessons.iter_mut();
    for supplied in lessons.filter(|lesson| lesson.route == "proxy") {
        supplied.as_sent = snapshot
            .for_project(project_id)
            .iter()
            .find(|lesson| lesson.id == supplied.lesson_id)
            .map(|lesson| AsSent {
                text: lesson.text.clone(),
                revision: Some(lesson.revision),
                at_step: false,
            });
    }
}

fn is_a_copied_line(known: &Supplies<'_>, lesson: &SuppliedLesson) -> bool {
    lesson.route != "proxy" && known.only_copied(lesson.lesson_id)
}

fn was_chosen_for_the_session(lesson: &SuppliedLesson) -> bool {
    lesson.route == "proxy" || lesson.score.is_some() || lesson.supplies.is_some()
}

pub async fn record_evidence(
    persist: &PersistHandle,
    (request_id, session): (i64, Uuid),
    evidence: &SupplyEvidence,
    placement: Placement,
) -> Inserted {
    let inserted =
        record_lessons(persist, (request_id, session), &evidence.lessons, placement).await;
    record_topics(persist, (request_id, session), &evidence.topics, placement).await;
    let (proxy, client): (Vec<CarriedCard>, Vec<CarriedCard>) = evidence
        .cards
        .iter()
        .cloned()
        .partition(|card| card.added_by_proxy);
    let at = (request_id, session);
    retry_cards(persist, at, &client, placement).await;
    record_proxy_cards(persist, at, &proxy, placement).await;
    inserted
}

fn take_assignments(session: &str, own_lane: bool, evidence: &mut SupplyEvidence) {
    for lesson in &mut evidence.lessons {
        lesson.sent_by = if own_lane {
            take(session, lesson.lesson_id)
        } else {
            SentBy::Unclear
        };
    }
}

async fn confirm_delivery(persist: &PersistHandle, session: Uuid, inserted: Inserted) {
    let confirmed = persist
        .lessons()
        .confirm_lesson_delivery(session, inserted)
        .await;
    if let Err(error) = confirmed {
        tracing::warn!(session_id = %session, %error, "lesson delivery not counted");
    }
}

async fn record_lessons(
    persist: &PersistHandle,
    (request_id, session): (i64, Uuid),
    lessons: &[SuppliedLesson],
    placement: Placement,
) -> Inserted {
    persist
        .lessons()
        .insert_supplied_lessons(request_id, session, lessons, placement)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(request_id, %error, "supplied lessons not recorded");
            Inserted::default()
        })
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
    (request_id, session): (i64, Uuid),
    cards: &[CarriedCard],
    placement: Placement,
) {
    let written = persist
        .lessons()
        .record_supplied_cards(request_id, session, cards, placement)
        .await;
    match written {
        Ok(rows) if (rows as usize) < cards.len() => {
            tokio::time::sleep(CARD_RECORD_RETRY).await;
            retry_cards(persist, (request_id, session), cards, placement).await;
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(request_id, %error, "proxy cards not recorded"),
    }
}

async fn retry_cards(
    persist: &PersistHandle,
    (request_id, session): (i64, Uuid),
    cards: &[CarriedCard],
    placement: Placement,
) {
    let written = persist
        .lessons()
        .record_supplied_cards(request_id, session, cards, placement)
        .await;
    if let Err(error) = written {
        tracing::warn!(request_id, %error, "supplied cards not recorded");
    }
}

#[cfg(test)]
#[path = "supplied_tests.rs"]
pub mod supplied_tests;
