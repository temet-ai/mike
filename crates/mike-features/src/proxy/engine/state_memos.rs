use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::state_prime::filter_replay::{append_rule, filtered_then_restarted, run_filter};
use super::state_prime::steerer_reminder;
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::filter::replay::ruleset_fingerprint;
use crate::injection::Admission;
use crate::repeated_notices::memory;
use crate::state::AppState;
use crate::state_store::{MemoKind, Primed, Read, prime_session, queue, session_memos, writer};
use crate::steerer::fleet::context::DebounceLedger;
use crate::store::models::{SystemPromptObservation, SystemPromptSource};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    queue().set_accepting(true);
    Ok((db.persist().await?, db))
}

async fn reopen(persist: &PersistHandle, session: &str) -> anyhow::Result<()> {
    let sink = PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    writer::flush_once(queue(), &sink, false).await;
    anyhow::ensure!(
        queue().is_empty(),
        "the write queue kept {} rows",
        queue().len()
    );
    session_memos().forget_all();
    session_memos().install_source(Arc::new(persist.clone()));
    anyhow::ensure!(!session_memos().is_known(session));
    let primed = prime_session(session, Duration::from_secs(5)).await;
    anyhow::ensure!(primed == Primed::Loaded, "prime answered {primed:?}");
    Ok(())
}

#[tokio::test]
async fn steer_debounce_turns_left_after_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let session = Uuid::new_v4().to_string();
    let mut ledger =
        DebounceLedger::load(&session, 7).ok_or_else(|| anyhow::anyhow!("no ledger"))?;
    assert!(ledger.check_and_record_fire("tests", 3));
    ledger.tick();

    reopen(&persist, &session).await?;
    assert_eq!(
        session_memos().get::<u32>(&session, MemoKind::SteerDebounce, "7:tests"),
        Read::Known(Some(Arc::new(2)))
    );
    let mut reopened =
        DebounceLedger::load(&session, 7).ok_or_else(|| anyhow::anyhow!("no ledger"))?;
    assert!(!reopened.check_and_record_fire("tests", 3));
    Ok(())
}

#[tokio::test]
async fn notices_seen_after_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let session = Uuid::new_v4().to_string();
    memory::remember(&session, [true, false, true]);

    reopen(&persist, &session).await?;
    assert_eq!(memory::seen_by(&session), Some([true, false, true]));
    Ok(())
}

#[tokio::test]
async fn notices_seen_before_a_request_after_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let session = Uuid::new_v4().to_string();
    memory::remember_asked(&session, Some("msg_1"), [false; 3]);
    memory::remember(&session, [false, true, false]);

    reopen(&persist, &session).await?;
    assert_eq!(memory::seen_at(&session, Some("msg_1")), Some([false; 3]));
    assert_eq!(
        memory::seen_at(&session, Some("msg_2")),
        Some([false, true, false])
    );
    Ok(())
}

#[tokio::test]
async fn wake_still_throttles_after_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session = Uuid::new_v4().to_string();
    state
        .injection_gate
        .record_wake(&session, &steerer_reminder());

    reopen(&persist, &session).await?;
    assert!(matches!(
        session_memos().get::<DateTime<Utc>>(&session, MemoKind::Wake, "steerer"),
        Read::Known(Some(_))
    ));
    assert_eq!(
        state
            .injection_gate
            .admit_for_request(&session, &steerer_reminder(), &[]),
        Admission::DeliverWakeThrottled
    );
    Ok(())
}

#[tokio::test]
async fn filter_replay_bytes_and_fingerprint_after_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session = Uuid::new_v4().to_string();
    let cfg = FilterConfig {
        rules: vec![append_rule(62)],
    };
    let first = run_filter(&state, &session, &cfg, TurnOrigin::PrimaryFirst).await;
    assert_eq!(first.reason.as_deref(), Some("filter_rule_matched"));
    let captured = state
        .system_replay
        .get(&session)
        .ok_or_else(|| anyhow::anyhow!("no replay captured"))?;

    reopen(&persist, &session).await?;
    let read_back = state
        .system_replay
        .get(&session)
        .ok_or_else(|| anyhow::anyhow!("no replay after reopen"))?;
    assert_eq!(*read_back, *captured);
    assert!(read_back.matches_ruleset(ruleset_fingerprint(&cfg, None)));
    let later = run_filter(&state, &session, &cfg, TurnOrigin::Primary).await;
    assert_eq!(later.reason.as_deref(), Some("filter_replay_applied"));
    assert_eq!(later.bytes, first.bytes);
    Ok(())
}

async fn record_filtered_request(
    persist: &PersistHandle,
    session: &str,
    rule_id: i64,
) -> anyhow::Result<()> {
    let mut request = crate::store::tests::make_test_request(None, session);
    request.system_prompt = SystemPromptObservation {
        prompt_sha256: Some(format!("{:064x}", 0x632)),
        blocks: Some(serde_json::json!([])),
        composition_id: None,
        composition_applied: false,
        unknown_blocks: None,
        filter_modified: true,
        firing_rule_ids: vec![rule_id],
        source: SystemPromptSource::Exact,
    };
    persist
        .insert_request_initial(&request, true, IdMode::Ensure)
        .await?;
    Ok(())
}

#[tokio::test]
async fn filter_replay_unknown_recover_sends_the_first_bytes() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    let (rule_id, _) = persist.proxy().insert_filter_rule(&append_rule(0)).await?;
    let cfg = FilterConfig {
        rules: vec![append_rule(rule_id)],
    };
    let session = Uuid::new_v4().to_string();
    let first = filtered_then_restarted(&state, &session, &cfg).await?;
    record_filtered_request(&persist, &session, rule_id).await?;

    let later = run_filter(&state, &session, &cfg, TurnOrigin::Primary).await;
    assert!(later.enabled);
    assert_eq!(later.reason.as_deref(), Some("filter_replay_applied"));
    assert_eq!(later.bytes, first.bytes);
    Ok(())
}

#[tokio::test]
async fn legacy_replay_after_reopen_rejects_reassigned_and_global_rules() -> anyhow::Result<()> {
    use super::state_prime::filter_replay::{claude_code_body, run_for_project};
    let (persist, db) = connect().await?;
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session = Uuid::new_v4().to_string();
    let mut rule = append_rule(62);
    rule.project_id = Some(1);
    rule.text = Some(" PRIVATE-A".into());
    let mut cfg = FilterConfig { rules: vec![rule] };
    let first = run_for_project(&state, &session, &cfg, TurnOrigin::PrimaryFirst, Some(1)).await;
    assert!(String::from_utf8_lossy(&first.bytes).contains("PRIVATE-A"));
    let captured = state
        .system_replay
        .get(&session)
        .ok_or_else(|| anyhow::anyhow!("no original replay"))?;
    let mut legacy = serde_json::to_value(captured.as_ref())?;
    let scope = legacy.as_object_mut().and_then(|obj| obj.remove("scope"));
    assert_eq!(scope, Some(serde_json::json!({"Project":1})));
    session_memos().put(
        &session,
        MemoKind::FilterReplay,
        "",
        serde_json::json!({"Replay":{"replay":legacy,"written_at":Utc::now()}}),
        None,
    );
    reopen(&persist, &session).await?;
    assert!(state.system_replay.has(&session));
    for (scope, project) in [(Some(2), Some(2)), (None, Some(2)), (None, None)] {
        cfg.rules[0].project_id = scope;
        cfg.rules[0].text = Some(" DIFFERENT".into());
        let later = run_for_project(&state, &session, &cfg, TurnOrigin::Primary, project).await;
        assert_eq!(
            later.reason.as_deref(),
            Some("filter_replay_project_unknown")
        );
        assert_eq!(later.bytes, claude_code_body());
    }
    db.cleanup().await
}
