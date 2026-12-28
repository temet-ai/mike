use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use super::super::resolve::ThreadFacts;
use super::super::snapshot::{KeeperSnapshot, ProjectThreads, ThreadEntry, ThreadLog};
use super::super::supply::Carrier;
use super::{CardAsk, card_for};
use crate::config::ProxyConfig;
use crate::lesson_cache::supply_hold::{
    AskedBy, Item, K_TURNS, Mark, Standing, asked, cards_supplied, sent, supplies,
};
use crate::session_state::SessionKind;
use crate::session_state::actors::{SessionView, calls};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const PROJECT: i64 = 3;

fn snapshot_linking(sessions: &[Uuid]) -> KeeperSnapshot {
    snapshot_linking_with(sessions, ThreadLog::default())
}

fn snapshot_linking_with(sessions: &[Uuid], log: ThreadLog) -> KeeperSnapshot {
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
            linked_sessions: sessions.iter().copied().collect::<BTreeSet<_>>(),
            checkout_dirs: BTreeSet::new(),
        },
        text: Arc::from("Work thread `alpha` (implementing) [thread:alpha]"),
        content_hash: "h".to_owned(),
        stale_text: None,
        state_at: None,
        log,
    };
    KeeperSnapshot {
        generation: 1,
        projects: HashMap::from([(
            PROJECT,
            Arc::new(ProjectThreads {
                threads: vec![entry],
                closed: Vec::new(),
            }),
        )]),
        loaded: true,
    }
}

fn known_session(persist: &PersistHandle, session_id: i64, kind: SessionKind) -> Uuid {
    let uuid = Uuid::new_v4();
    let epoch = persist.id_cache.session_epoch();
    persist.id_cache.remember_session(epoch, uuid, session_id);
    calls::remember([SessionView {
        session_uuid: Some(uuid),
        kind: Some(kind),
        last_active_at: Some(Utc::now()),
        ..SessionView::unknown(session_id)
    }]);
    uuid
}

fn ask(session: Uuid) -> CardAsk<'static> {
    CardAsk {
        session,
        project_id: Some(PROJECT),
        prompt: Some("can we continue with the open epic"),
        cwd: None,
        carrier: Carrier::Mod,
    }
}

#[tokio::test]
async fn memory_keeper_card_skips_print_session() -> anyhow::Result<()> {
    calls::clear();
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let print = known_session(&persist, 990_101, SessionKind::Print);
    let person = known_session(&persist, 990_102, SessionKind::Interactive);
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    state
        .keeper_snapshot
        .store(Arc::new(snapshot_linking(&[print, person])));

    assert!(card_for(&state, &ask(print)).await.is_none());
    assert!(card_for(&state, &ask(person)).await.is_some());
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn card_for_a_delivered_card_is_not_given_again_for_the_same_prompt() -> anyhow::Result<()> {
    let me = Uuid::new_v4();
    let log = ThreadLog {
        latest_ord: Some(4),
        writer_ords: [(Uuid::new_v4(), 4)].into_iter().collect(),
        unattributed_ord: None,
    };
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state
        .keeper_snapshot
        .store(Arc::new(snapshot_linking_with(&[me], log)));

    assert!(card_for(&state, &ask(me)).await.is_some());
    assert!(card_for(&state, &ask(me)).await.is_none());
    Ok(())
}

#[tokio::test]
async fn card_for_supply_hold_leaves_the_count_of_a_for_prompt_ask_to_its_route()
-> anyhow::Result<()> {
    let me = Uuid::new_v4();
    let session = me.to_string();
    let other = Item::Card(77);
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    cards_supplied(&session, &[(other, Mark::default())], None);
    for prompt in 1..=K_TURNS {
        let words = ask(me).prompt.unwrap_or_default();
        asked(&session, AskedBy::ForPrompt, words);
        sent(&session, &format!("id {prompt}"), words);
        card_for(&state, &ask(me)).await;
    }
    let standing = supplies(&session).standing(other, |_| false);
    assert_eq!(standing, Standing::Held);
    Ok(())
}
