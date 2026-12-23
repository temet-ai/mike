use std::collections::{HashMap, HashSet};

use serde_json::json;

use super::session_lessons::{SessionLessonsRequest, apply_session_lessons_counted};
use super::session_lessons_query::{Captured, Steps, conversation_ask};
use super::supply_floor::rows_tests::{
    asked_bodies, decider, ready_session, reply, stub, wait_background,
};
use super::test_support::noop_push_deps;
use super::{RemindersConfig, RemindersOutcome};
use crate::extract::request::TurnOrigin;
use crate::lesson_cache::SessionAudience;
use crate::lesson_cache::marks::ChangeMark;
use crate::lesson_cache::relevance::VectorsKey;
use crate::lesson_delivery::supply_tally::SupplyTally;
use crate::lesson_worker::LessonSnapshot;
use crate::llm::decisions::point::Decider;
use crate::store::models::RequestId;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const PROJECT: i64 = 1;
const MODEL: &str = "m";
const APPROVED: i64 = 1;
const HELD: i64 = 2;

fn step_body(prompt: &str, command: &str) -> anyhow::Result<Vec<u8>> {
    Ok(serde_json::to_vec(&json!({"messages": [
        {"role": "user", "content": prompt},
        {"role": "assistant", "content": [
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": command}}
        ]},
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": "done"}
        ]}
    ]}))?)
}

fn vector_for(text: &str) -> Vec<f32> {
    let near = |word: &str| f32::from(u8::from(text.contains(word)));
    vec![near("pkill"), near("rebase"), 0.1]
}

async fn snapshot() -> LessonSnapshot {
    let texts = [
        "pkill also matches the terminal",
        "rebase keeps the branch flat",
    ];
    let snapshot = LessonSnapshot::from_pairs([(
        PROJECT,
        texts
            .iter()
            .map(|text| ("correction".to_owned(), (*text).to_owned()))
            .collect(),
    )]);
    let documents = HashMap::from([
        (APPROVED, vector_for(texts[0])),
        (HELD, vector_for(texts[1])),
    ]);
    let key = VectorsKey {
        model_name: MODEL.to_owned(),
        fingerprint: ChangeMark {
            generation: 1,
            expired: 0,
        },
        eligible: HashSet::from([APPROVED, HELD]),
    };
    snapshot
        .relevance
        .take_pending(MODEL, Some((key, documents)))
        .await;
    snapshot
}

struct Asking<'a> {
    snapshot: &'a LessonSnapshot,
    decider: &'a Decider,
    session: &'a str,
}

impl Asking<'_> {
    async fn step(&self, turn: u64, command: &str) -> anyhow::Result<(Vec<i64>, SupplyTally)> {
        let body = step_body("tidy the release notes", command)?;
        let captured = Captured {
            turn: Some(RequestId::from_raw(turn)),
            ..Captured::default()
        };
        let ask = conversation_ask(&body, &captured, Steps::Newest);
        let relevance = &self.snapshot.relevance;
        for text in [&ask.query, &ask.step] {
            if let Some((key, embedded)) = relevance.query_to_embed(text).await {
                relevance
                    .cache_query(MODEL, MODEL, key, vector_for(&embedded))
                    .await;
            }
        }
        let counted = apply_session_lessons_counted(
            SessionLessonsRequest {
                body_bytes: &body,
                session_id: self.session,
                project_id: Some(PROJECT),
                is_tool_loop: true,
                turn_origin: &TurnOrigin::Primary,
                snapshot: self.snapshot,
                cfg: &RemindersConfig {
                    inject_lessons: true,
                    ..Default::default()
                },
                recall_injector_enabled: false,
                request_id: RequestId::next(),
                push_deps: &noop_push_deps(),
                audience: SessionAudience::Operator,
            },
            &ask,
            Some(self.decider),
        )
        .await;
        let supplied = match counted.outcome {
            RemindersOutcome::Appended {
                source_finding_ids, ..
            } => source_finding_ids,
            _ => Vec::new(),
        };
        let tally = counted.supply.map(|supply| supply.tally);
        Ok((supplied, tally.unwrap_or_default()))
    }
}

#[tokio::test]
async fn apply_session_lessons_step_lesson_approved_later_is_supplied_on_the_turns_next_step()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(APPROVED, 0.9), (HELD, 0.1)])).await;
    let decider = decider(&server, &persist)?;
    let snapshot = snapshot().await;
    for (first, next_turn, expected) in [
        ("pkill -f app", 70, vec![APPROVED]),
        ("pkill -f app", 71, vec![]),
        ("git rebase main", 70, vec![]),
    ] {
        let session = ready_session(&persist).await?;
        let asking = Asking {
            snapshot: &snapshot,
            decider: &decider,
            session: &session,
        };
        let (at_once, _) = asking.step(70, first).await?;
        assert!(at_once.is_empty(), "{first}: {at_once:?}");
        wait_background(&session).await?;
        let (next, tally) = asking.step(next_turn, "git log").await?;
        assert_eq!(next, expected, "{first}, then a step of turn {next_turn}");
        let unmatched = 2 - tally.supplied;
        let counts = (tally.below_floor + tally.jev_held_earlier, tally.jev_held);
        assert_eq!(counts, (unmatched, 0), "{first}, turn {next_turn}");
    }
    let asked = asked_bodies(&server).await;
    assert_eq!(asked.len(), 3);
    assert!(asked[0].contains("Bash pkill -f app"), "{}", asked[0]);

    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn apply_session_lessons_lesson_held_on_a_weak_match_is_asked_again_on_a_better_one()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(APPROVED, 0.1), (HELD, 0.1)])).await;
    let decider = decider(&server, &persist)?;
    let snapshot = snapshot().await;
    let session = ready_session(&persist).await?;
    let asking = Asking {
        snapshot: &snapshot,
        decider: &decider,
        session: &session,
    };
    for (command, questions) in [
        ("rg pkill rebase", 1),
        ("rg pkill rebase docs", 1),
        ("git rebase main", 2),
        ("git rebase main", 2),
    ] {
        let (supplied, _) = asking.step(70, command).await?;
        assert!(supplied.is_empty(), "{command}");
        wait_background(&session).await?;
        assert_eq!(asked_bodies(&server).await.len(), questions, "{command}");
    }
    let asked = asked_bodies(&server).await;
    assert!(asked[1].contains("lesson_2") && !asked[1].contains("lesson_1"));

    persist.pool().close().await;
    db.cleanup().await
}
