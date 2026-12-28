use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use super::super::resolve::{Pick, Resolution, ThreadFacts};
use super::super::snapshot::{KeeperSnapshot, ProjectThreads, ThreadEntry, ThreadLog};
use super::super::supply::{Carrier, SESSION_CURRENT, Supply, SupplyRequest, supply};
use super::gate;
use crate::lesson_cache::supply_hold::{AskedBy, Item, K_TURNS, asked, cards_supplied, supplies};

const PROJECT: i64 = 7;

fn thread(thread_id: i64, slug: &str, me: Uuid, others_ord: Option<i64>) -> ThreadEntry {
    let log = ThreadLog {
        latest_ord: others_ord,
        writer_ords: others_ord
            .map(|ord| (Uuid::from_u128(77), ord))
            .into_iter()
            .collect(),
        unattributed_ord: None,
    };
    ThreadEntry {
        thread_id,
        facts: ThreadFacts {
            slug: slug.to_owned(),
            title: format!("{slug} title"),
            goal: format!("{slug} goal"),
            goal_ends_at: None,
            status: "implementing".to_owned(),
            branch: None,
            worktree: None,
            last_session_uuid: None,
            last_checkpoint_at: Utc::now() - chrono::Duration::hours(2),
            linked_sessions: BTreeSet::from([me]),
            checkout_dirs: BTreeSet::new(),
        },
        text: Arc::from(format!("Work thread `{slug}` at {others_ord:?}").as_str()),
        content_hash: "h".to_owned(),
        stale_text: None,
        state_at: None,
        log,
    }
}

fn snapshot(threads: Vec<ThreadEntry>) -> KeeperSnapshot {
    KeeperSnapshot {
        generation: 1,
        projects: HashMap::from([(
            PROJECT,
            Arc::new(ProjectThreads {
                threads,
                closed: Vec::new(),
            }),
        )]),
        loaded: true,
    }
}

fn request<'a>(session: Uuid, id: &'a str) -> SupplyRequest<'a> {
    SupplyRequest {
        session,
        project_id: Some(PROJECT),
        prompt: Some("where are we"),
        cwd: None,
        branch: None,
        recent: Vec::new(),
        carrier: Carrier::Proxy,
        now: Utc::now(),
        supplies: supplies(id),
    }
}

fn at_prompt(session: Uuid, prompt: u32, snapshot: &KeeperSnapshot) -> Supply {
    let id = session.to_string();
    asked(&id, AskedBy::Proxy, &format!("prompt {prompt}"));
    let out = supply(snapshot, &request(session, &id));
    cards_supplied(&id, &out.delivered, None);
    out
}

fn prompts_with_a_card(session: Uuid, snapshot: &KeeperSnapshot, prompts: u32) -> Vec<u32> {
    (1..=prompts)
        .filter(|prompt| at_prompt(session, *prompt, snapshot).block.is_some())
        .collect()
}

#[test]
fn supply_hold_card_waits_k_prompts_and_comes_again_with_a_faded_score() {
    let me = Uuid::new_v4();
    let snapshot = snapshot(vec![thread(1, "alpha", me, Some(4))]);
    let score = |out: &Supply| out.record.as_ref().and_then(|record| record.score);
    let first = at_prompt(me, 1, &snapshot);
    assert!(first.block.is_some());
    for prompt in 2..=K_TURNS + 1 {
        let out = at_prompt(me, prompt, &snapshot);
        let resolution = out.record.map(|record| record.resolution);
        assert!(out.block.is_none(), "prompt {prompt}");
        assert_eq!(resolution, Some(SESSION_CURRENT));
    }
    let again = at_prompt(me, K_TURNS + 2, &snapshot);
    assert_eq!(again.block, first.block);
    let halved = score(&first).zip(score(&again));
    assert!(halved.is_some_and(|(one, two)| (two - one / 2.0).abs() < 1e-9));
}

#[test]
fn supply_hold_list_of_threads_without_a_log_does_not_go_with_every_prompt() {
    let me = Uuid::new_v4();
    let threads = vec![thread(1, "alpha", me, None), thread(2, "beta", me, None)];
    let given = prompts_with_a_card(me, &snapshot(threads), 30);
    assert_eq!(given, [1, 1 + K_TURNS + 1, 1 + 2 * (K_TURNS + 1)]);
}

#[test]
fn supply_hold_new_entry_of_another_session_clears_the_hold() {
    let me = Uuid::new_v4();
    let at = |ord| snapshot(vec![thread(1, "alpha", me, Some(ord))]);
    assert!(at_prompt(me, 1, &at(4)).block.is_some());
    assert!(at_prompt(me, 2, &at(4)).block.is_none());
    assert!(at_prompt(me, 3, &at(5)).block.is_some());
    assert!(at_prompt(me, 4, &at(5)).block.is_none());
}

#[test]
fn supply_hold_full_card_holds_its_list_line_but_a_line_does_not_hold_the_card() {
    let me = Uuid::new_v4();
    let alpha = || thread(1, "alpha", me, Some(4));
    let both = snapshot(vec![alpha(), thread(2, "beta", me, Some(4))]);
    assert!(at_prompt(me, 1, &snapshot(vec![alpha()])).block.is_some());
    let list = at_prompt(me, 2, &both);
    let items: Vec<Item> = list.delivered.iter().map(|(item, _)| *item).collect();
    assert_eq!(items, [Item::CardLine(2)]);
    let beta = snapshot(vec![thread(2, "beta", me, Some(4))]);
    assert!(at_prompt(me, 3, &beta).block.is_some());
}

#[test]
fn supply_hold_weak_match_waits_until_its_faded_score_passes_again() {
    let me = Uuid::new_v4();
    let snapshot = snapshot(vec![thread(1, "alpha", me, Some(4))]);
    let id = me.to_string();
    let project = &snapshot.projects[&PROJECT];
    let weak = || {
        Resolution::One(Pick {
            slug: "alpha".to_owned(),
            score: 0.4,
            signals: Vec::new(),
        })
    };
    at_prompt(me, 1, &snapshot);
    let passes = |prompt: u32| {
        asked(&id, AskedBy::Proxy, &format!("prompt {prompt}"));
        !gate(project, &request(me, &id), weak()).current
    };
    let first = (2..=40).find(|prompt| passes(*prompt));
    assert_eq!(first, Some(1 + K_TURNS + 4));
}
