use std::sync::Arc;

use bytes::Bytes;
use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use super::client_context_tests::{
    apply_with, apply_with_body, body_carrying, reason_code, state_with_identity_toggle,
};
use super::self_identity::self_identity_text;
use super::stage::SelfIdentityStage;
use super::stage_test_support::{StageCtxFixture, make_ctx};
use crate::client_takes::{self, TakeKey};
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::held_blocks::scan::blocks_in;
use crate::lesson_cache::LessonSnapshot;
use crate::pipeline::StageBody;
use crate::state::AppState;

const IDENTITY: &str = "proxy-self-identity";

fn keys_of(text: &str) -> Vec<TakeKey> {
    blocks_in(text).iter().map(TakeKey::from).collect()
}

fn other_key() -> TakeKey {
    TakeKey {
        source: IDENTITY.to_owned(),
        sha256: "0".repeat(64),
    }
}

fn pending(id: &str) -> bool {
    client_takes::pending_source(id, IDENTITY)
}

fn tail(text: &str) -> Vec<crate::held_blocks::BlockKey> {
    blocks_in(text)
}

async fn observe(state: &AppState, id: &str, raw: Vec<u8>) {
    let resolved = state.resolve_session_toggles(id);
    let filter_cfg = FilterConfig::default();
    let snapshot = LessonSnapshot::default();
    let origin = TurnOrigin::PrimaryFirst;
    let ctx = make_ctx(StageCtxFixture {
        state,
        session_toggles: &resolved,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &origin,
        session_id: id,
        cwd: "proj",
        project_id: None,
        is_tool_loop: false,
        subagent_persona: None,
    });
    let mut body = StageBody::new(Bytes::from(raw), "orig".to_string());
    drop(crate::pipeline::held::observe(&ctx, &mut body));
}

#[tokio::test]
async fn client_take_pending_holds_self_identity_for_an_undeclared_session() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let id = Uuid::new_v4().to_string();
    let text = self_identity_text(&id);
    assert!(!crate::client_stages::serves(
        &id,
        crate::client_stages::SELF_IDENTITY
    ));
    client_takes::keep(&id, "t-1", Utc::now(), keys_of(&text));
    let body = apply_with(&state, &id, &SelfIdentityStage).await?;
    assert!(!body.filter_applied(), "the proxy adds no copy");
    assert_eq!(reason_code(body), "self_identity_client_take_pending");
    Ok(())
}

#[tokio::test]
async fn client_take_settles_by_key_when_the_forwarded_request_carries_it() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let id = Uuid::new_v4().to_string();
    let text = self_identity_text(&id);
    client_takes::keep(&id, "t-1", Utc::now(), keys_of(&text));
    observe(&state, &id, body_carrying(&text)?).await;
    assert!(!pending(&id));
    let body = apply_with(&state, &id, &SelfIdentityStage).await?;
    assert_ne!(reason_code(body), "self_identity_client_take_pending");
    Ok(())
}

#[tokio::test]
async fn client_take_settles_by_source_when_the_key_differs() -> anyhow::Result<()> {
    let id = Uuid::new_v4().to_string();
    client_takes::keep(&id, "t-1", Utc::now(), vec![other_key()]);
    let settled = client_takes::settle(&id, &tail(&self_identity_text(&id)), &[], Utc::now());
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].outcome, client_takes::PLACED_BY_SOURCE);
    assert!(!pending(&id));
    Ok(())
}

#[tokio::test]
async fn client_take_settles_after_a_partial_cut_then_the_rest_seen() -> anyhow::Result<()> {
    let id = Uuid::new_v4().to_string();
    let text = self_identity_text(&id);
    let mut keys = keys_of(&text);
    keys.push(other_key());
    client_takes::keep(&id, "t-1", Utc::now(), keys);
    client_takes::cut(&id, "t-1", vec![other_key()], Utc::now());
    assert!(pending(&id), "the uncut block is still waiting");
    let settled = client_takes::settle(&id, &tail(&text), &[], Utc::now());
    assert_eq!(settled[0].outcome, client_takes::PLACED);
    assert!(!pending(&id));
    Ok(())
}

#[tokio::test]
async fn client_take_settles_after_the_rest_seen_then_a_partial_cut() -> anyhow::Result<()> {
    let id = Uuid::new_v4().to_string();
    let text = self_identity_text(&id);
    let mut keys = keys_of(&text);
    keys.push(other_key());
    client_takes::keep(&id, "t-1", Utc::now(), keys);
    assert!(client_takes::settle(&id, &tail(&text), &[], Utc::now()).is_empty());
    assert!(pending(&id), "the cut block was not reported yet");
    client_takes::cut(&id, "t-1", vec![other_key()], Utc::now());
    assert!(!pending(&id));
    Ok(())
}

#[tokio::test]
async fn client_take_stays_pending_across_a_compaction() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let id = Uuid::new_v4().to_string();
    let text = self_identity_text(&id);
    client_takes::keep(&id, "t-1", Utc::now(), keys_of(&text));
    crate::held_blocks::note_context_reset(&id);
    let compacted = serde_json::to_vec(&serde_json::json!({
        "thread": {"type": "create"},
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": "This session is being continued from a previous conversation that ran out of context."}]},
        ],
    }))?;
    observe(&state, &id, compacted).await;
    assert!(pending(&id));
    let body = apply_with(&state, &id, &SelfIdentityStage).await?;
    assert_eq!(reason_code(body), "self_identity_client_take_pending");
    Ok(())
}

#[tokio::test]
async fn client_take_dropped_stops_holding_the_proxy_back() -> anyhow::Result<()> {
    let id = Uuid::new_v4().to_string();
    client_takes::keep(&id, "t-1", Utc::now(), keys_of(&self_identity_text(&id)));
    client_takes::drop_take(&id, "t-1", client_takes::DropReason::Superseded, Utc::now());
    assert!(!pending(&id));
    Ok(())
}

#[tokio::test]
async fn client_take_survives_restart() -> anyhow::Result<()> {
    let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let memos = crate::state_store::session_memos();
    memos.install_source(Arc::new(persist.clone()));
    crate::state_store::queue().set_accepting(true);
    let state = state_with_identity_toggle(true).await?;
    let id = Uuid::new_v4().to_string();
    client_takes::keep(&id, "t-1", Utc::now(), keys_of(&self_identity_text(&id)));
    let sink = crate::store::persistence::state::PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    crate::state_store::writer::flush_once(crate::state_store::queue(), &sink, false).await;
    memos.forget_all();
    assert!(!pending(&id), "a fresh handle knows nothing before boot");
    let boot = persist
        .load_boot_memos(Utc::now() - TimeDelta::hours(24), 256)
        .await?;
    memos.fill_boot(boot.rows, &boot.primed, boot.held);
    let body = apply_with_body(
        &state,
        &id,
        &SelfIdentityStage,
        super::stage_test_support::user_turn_body()?,
    )
    .await?;
    assert_eq!(reason_code(body), "self_identity_client_take_pending");
    db.cleanup().await
}
