use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::Result;
use bytes::Bytes;
use chrono::Utc;
use serde_json::json;

use super::super::resolve::ThreadFacts;
use super::super::snapshot::{KeeperSnapshot, ProjectThreads, ThreadEntry, ThreadLog};
use super::*;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_worker::LessonSnapshot;
use crate::pipeline::StageBody;
use crate::reminders::stage_test_support::{StageCtxFixture, make_ctx};

const ROOT: &str = "/work/stage-app";

fn nth_session(n: u128) -> Uuid {
    Uuid::from_u128((n + 1) * 7919)
}

fn snapshot_with_linked(session: Uuid) -> KeeperSnapshot {
    snapshot_with_log(session, ThreadLog::default())
}

fn snapshot_with_log(session: Uuid, log: ThreadLog) -> KeeperSnapshot {
    let entry = ThreadEntry {
        thread_id: 9,
        facts: ThreadFacts {
            slug: "alpha".to_owned(),
            title: "Alpha".to_owned(),
            goal: "alpha goal".to_owned(),
            goal_ends_at: None,
            status: "implementing".to_owned(),
            branch: None,
            worktree: None,
            last_session_uuid: None,
            last_checkpoint_at: Utc::now() - chrono::Duration::hours(2),
            linked_sessions: BTreeSet::from([session]),
            checkout_dirs: BTreeSet::new(),
        },
        text: Arc::from("Work thread `alpha` (implementing) [thread:alpha]"),
        content_hash: "h".to_owned(),
        stale_text: None,
        state_at: None,
        log,
    };
    let mut projects = HashMap::new();
    projects.insert(
        3,
        Arc::new(ProjectThreads {
            threads: vec![entry],
            closed: Vec::new(),
        }),
    );
    KeeperSnapshot {
        generation: 1,
        projects,
        loaded: true,
    }
}

fn body(prompt: &str) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&json!({
        "model": "claude-sonnet-4",
        "messages": [{"role": "user", "content": [{"type": "text", "text": prompt}]}],
    }))?)
}

async fn run_stage(session: Uuid, prompt: &str) -> Result<StageBody> {
    run_stage_with(session, prompt, snapshot_with_linked(session)).await
}

async fn run_stage_with(
    session: Uuid,
    prompt: &str,
    snapshot: KeeperSnapshot,
) -> Result<StageBody> {
    run_stage_on(session, body(prompt)?, snapshot).await
}

async fn run_stage_on(session: Uuid, raw: Vec<u8>, snapshot: KeeperSnapshot) -> Result<StageBody> {
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    crate::state::serve_every_stage_for_tests(&state);
    state.keeper_snapshot.store(Arc::new(snapshot));
    let id = session.to_string();
    let toggles = state.resolve_session_toggles(&id);
    let filter_cfg = FilterConfig::default();
    let lessons = LessonSnapshot::default();
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lessons,
        turn_origin: &origin,
        session_id: &id,
        cwd: ROOT,
        project_id: Some(3),
        is_tool_loop: false,
        subagent_persona: None,
    });
    crate::held_blocks::begin(&id, 1, &raw);
    let mut stage_body = StageBody::new(Bytes::from(raw), "orig".to_owned());
    MemoryKeeperStage.apply(&ctx, &mut stage_body).await;
    Ok(stage_body)
}

#[tokio::test]
async fn apply_continue_prompt_appends_the_card_to_the_last_user_turn() -> Result<()> {
    let session = nth_session(0);
    let out = run_stage(session, "can we continue with the open epic").await?;
    assert!(out.filter_applied());
    let text = String::from_utf8_lossy(out.body()).into_owned();
    assert!(text.contains("source=\\\"memory-keeper\\\""));
    assert!(text.contains("Work thread `alpha`"));
    Ok(())
}

#[tokio::test]
async fn apply_same_prompt_twice_gives_byte_identical_bodies() -> Result<()> {
    let first = run_stage(nth_session(0), "where are we").await?;
    let second = run_stage(nth_session(5), "where are we").await?;
    assert_eq!(first.body(), second.body());
    Ok(())
}

#[tokio::test]
async fn apply_body_already_carrying_a_card_marker_is_left_unchanged() -> Result<()> {
    let session = nth_session(0);
    let out = run_stage(session, "continue [keeper:abcdef012345] earlier card").await?;
    assert!(!out.filter_applied());
    Ok(())
}

#[tokio::test]
async fn apply_session_served_by_a_client_is_left_unchanged() -> Result<()> {
    let session = nth_session(1);
    crate::client_stages::declare(&session.to_string(), &[crate::client_stages::MEMORY_KEEPER]);
    let out = run_stage(session, "continue").await?;
    assert!(!out.filter_applied());
    Ok(())
}

#[tokio::test]
async fn apply_unspliceable_body_is_left_unchanged_and_recorded() -> Result<()> {
    let session = nth_session(2);
    let raw = br#"{"model":"claude-sonnet-4","messages":[{"role":"user","content":"continue"},{"role":"user","content":7}]}"#.to_vec();
    let out = run_stage_on(session, raw.clone(), snapshot_with_linked(session)).await?;
    assert!(!out.filter_applied());
    assert_eq!(out.body().as_ref(), raw.as_slice());
    let manifest = out.into_parts().manifest.finish("orig".to_owned());
    assert_eq!(manifest.stages[0].reason_code, "memory_keeper_unspliceable");
    Ok(())
}

#[test]
fn carries_marker_finds_the_marker_only_when_present() {
    assert!(carries_marker(b"x [keeper:0123] y"));
    assert!(!carries_marker(b"no card here"));
}

#[tokio::test]
async fn keeper_prompts_continuation_takes_earlier_prompts_from_the_captured_requests() -> Result<()>
{
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    let id = nth_session(2).to_string();
    let mut earlier = crate::reminders::test_support::sample_request(
        crate::store::models::RequestId::next(),
        &id,
    );
    earlier.human_prompt = "fix the deploy script".to_owned();
    state.store.write().await.hold_prompt(&earlier);
    let toggles = state.resolve_session_toggles(&id);
    let filter_cfg = FilterConfig::default();
    let lessons = LessonSnapshot::default();
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lessons,
        turn_origin: &origin,
        session_id: &id,
        cwd: ROOT,
        project_id: Some(3),
        is_tool_loop: false,
        subagent_persona: None,
    });
    let continuation = serde_json::to_vec(&json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": "and now the tests"}]}],
    }))?;

    let prompts = keeper_prompts(&ctx, &continuation).await;

    assert_eq!(prompts, vec!["and now the tests", "fix the deploy script"]);
    Ok(())
}

#[tokio::test]
async fn stage_session_current_records_reason_code() -> Result<()> {
    let session = nth_session(3);
    let log = ThreadLog {
        latest_ord: Some(5),
        writer_ords: [(session, 5), (nth_session(4), 4)].into_iter().collect(),
        unattributed_ord: None,
    };
    let out = run_stage_with(session, "continue", snapshot_with_log(session, log)).await?;
    assert!(!out.filter_applied());
    let manifest = out.into_parts().manifest.finish("orig".to_owned());
    let reasons: Vec<&str> = manifest
        .stages
        .iter()
        .filter(|stage| stage.stage == STAGE)
        .map(|stage| stage.reason_code.as_str())
        .collect();
    assert_eq!(reasons, vec!["memory_keeper_session_current"]);
    Ok(())
}
