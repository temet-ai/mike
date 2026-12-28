use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Result, bail};
use chrono::Duration;

use super::super::block::{KEEPER_MARKER_OPEN, KEEPER_SOURCE};
use super::super::resolve::ThreadFacts;
use super::super::snapshot::{KeeperSnapshot, ProjectThreads, ThreadEntry, ThreadLog};
use super::*;
use crate::lesson_cache::supply_hold::{cards_supplied, supplies};

fn now() -> DateTime<Utc> {
    DateTime::<Utc>::UNIX_EPOCH + Duration::seconds(1_794_225_600)
}

fn entry(slug: &str, linked: Option<Uuid>, status: &str) -> ThreadEntry {
    ThreadEntry {
        thread_id: 1,
        facts: ThreadFacts {
            slug: slug.to_owned(),
            title: format!("{slug} title"),
            goal: format!("{slug} goal"),
            goal_ends_at: None,
            status: status.to_owned(),
            branch: None,
            worktree: None,
            last_session_uuid: None,
            last_checkpoint_at: now() - Duration::days(1),
            linked_sessions: linked.into_iter().collect::<BTreeSet<_>>(),
            checkout_dirs: BTreeSet::new(),
        },
        text: Arc::from(format!("Work thread `{slug}` card text").as_str()),
        content_hash: format!("hash-{slug}"),
        stale_text: None,
        state_at: None,
        log: ThreadLog::default(),
    }
}

fn written(slug: &str, me: Uuid, writers: &[(Uuid, i64)]) -> ThreadEntry {
    let mut thread = entry(slug, Some(me), "implementing");
    thread.log = ThreadLog {
        latest_ord: writers.iter().map(|(_, ord)| *ord).max(),
        writer_ords: writers.iter().copied().collect(),
        unattributed_ord: None,
    };
    thread
}

fn another_session() -> Uuid {
    Uuid::from_u128(2)
}

fn snapshot(threads: Vec<ThreadEntry>) -> KeeperSnapshot {
    let mut projects = HashMap::new();
    projects.insert(
        7,
        Arc::new(ProjectThreads {
            threads,
            closed: Vec::new(),
        }),
    );
    KeeperSnapshot {
        generation: 1,
        projects,
        loaded: true,
    }
}

#[test]
fn supply_a_thread_the_session_wrote_in_another_project_is_offered_too() -> Result<()> {
    let me = a_session();
    let mut snap = snapshot(vec![entry("beta", None, "active")]);
    snap.projects.insert(
        8,
        Arc::new(ProjectThreads {
            threads: vec![
                entry("alpha", Some(me), "implementing"),
                entry("gamma", Some(another_session()), "implementing"),
            ],
            closed: Vec::new(),
        }),
    );
    let Some(threads) = snap.threads_for(7, me) else {
        bail!("expected threads")
    };
    let slugs: Vec<&str> = threads
        .threads
        .iter()
        .map(|thread| thread.facts.slug.as_str())
        .collect();
    assert_eq!(slugs, vec!["beta", "alpha"]);
    let out = supply(
        &snap,
        &request(me, Some("can we continue with the open epic")),
    );
    assert_eq!(
        out.record.and_then(|record| record.thread_slug).as_deref(),
        Some("alpha")
    );
    assert!(
        snap.threads_for(9, another_session())
            .is_some_and(|own| own.threads.len() == 1)
    );
    assert!(snap.threads_for(9, Uuid::from_u128(77)).is_none());
    Ok(())
}

const ME: &str = "00000000-0000-0000-0000-000000000001";

fn a_session() -> Uuid {
    Uuid::from_u128(1)
}

fn request(session: Uuid, prompt: Option<&str>) -> SupplyRequest<'_> {
    SupplyRequest {
        session,
        project_id: Some(7),
        prompt,
        cwd: None,
        branch: None,
        recent: Vec::new(),
        carrier: Carrier::Tether,
        now: now(),
        supplies: supplies(ME),
    }
}

#[test]
fn supply_continue_prompt_with_linked_thread_returns_its_card_in_the_wrapper() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![
        entry("alpha", Some(me), "implementing"),
        entry("beta", None, "active"),
    ]);
    let out = supply(
        &snap,
        &request(me, Some("can we continue with the open epic")),
    );
    let Some(block) = out.block else {
        bail!("expected a block")
    };
    assert!(block.text.starts_with(&format!(
        "<system-reminder source=\"{KEEPER_SOURCE}\">\n{KEEPER_MARKER_OPEN}"
    )));
    assert!(block.text.contains("Work thread `alpha` card text"));
    let Some(record) = out.record else {
        bail!("expected a record")
    };
    assert_eq!(record.thread_slug.as_deref(), Some("alpha"));
    assert_eq!(record.resolution, "one");
    assert_eq!(record.content_hash.as_deref(), Some("hash-alpha"));
    assert_eq!(record.thread_id, Some(1));
    assert_eq!(record.block_hash.as_deref(), Some(block.hash.as_str()));
    assert_eq!(record.card_text.as_deref(), Some(block.text.as_str()));
    assert!(record.score.is_some_and(|s| s > 0.0));
    assert!((record.chance - 1.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn supply_every_session_gets_the_card_none_is_held_back() -> Result<()> {
    for n in 1..=50_u128 {
        let me = Uuid::from_u128(n * 7919);
        let snap = snapshot(vec![entry("alpha", Some(me), "implementing")]);
        let out = supply(&snap, &request(me, Some("continue")));
        if out.block.is_none() {
            bail!("session {me} got no card")
        }
    }
    Ok(())
}

#[test]
fn supply_two_linked_threads_return_the_several_list_with_references() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![
        entry("alpha", Some(me), "implementing"),
        entry("beta", Some(me), "review"),
    ]);
    let out = supply(&snap, &request(me, Some("where are we")));
    let Some(block) = out.block else {
        bail!("expected a block")
    };
    assert!(
        block
            .text
            .contains("- alpha (implementing): alpha goal [thread:alpha]")
    );
    assert!(
        block
            .text
            .contains("- beta (review): beta goal [thread:beta]")
    );
    assert_eq!(out.record.map(|r| r.resolution), Some("several"));
    Ok(())
}

#[test]
fn supply_unknown_project_returns_nothing_and_records_nothing() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![entry("alpha", None, "implementing")]);
    let mut req = request(me, Some("continue"));
    req.project_id = Some(8);
    assert_eq!(supply(&snap, &req), Supply::nothing());
    Ok(())
}

#[test]
fn supply_unknown_project_with_a_thread_of_the_session_gives_its_card() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![entry("alpha", Some(me), "implementing")]);
    let mut req = request(me, Some("continue"));
    req.project_id = Some(8);
    let out = supply(&snap, &req);
    assert!(out.block.is_some_and(|b| b.text.contains("`alpha`")));
    Ok(())
}

#[test]
fn supply_no_prompt_with_linked_thread_returns_its_card() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![entry("alpha", Some(me), "implementing")]);
    let out = supply(&snap, &request(me, None));
    assert!(out.block.is_some_and(|b| b.text.contains("`alpha`")));
    Ok(())
}

#[test]
fn supply_closed_thread_is_not_supplied() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![entry("alpha", Some(me), "done")]);
    let out = supply(&snap, &request(me, Some("continue")));
    assert!(out.block.is_none());
    assert_eq!(out.record.map(|r| r.resolution), Some("none"));
    Ok(())
}

#[test]
fn supply_same_snapshot_and_prompt_give_byte_identical_blocks() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![
        entry("alpha", Some(me), "implementing"),
        entry("beta", Some(me), "review"),
    ]);
    let first = supply(&snap, &request(me, Some("where are we")));
    let second = supply(&snap, &request(me, Some("where are we")));
    assert_eq!(first.block, second.block);
    Ok(())
}

#[test]
fn supply_to_writer_of_newest_entry_declines_session_current() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![written(
        "alpha",
        me,
        &[(me, 5), (another_session(), 3)],
    )]);
    let out = supply(&snap, &request(me, Some("continue")));
    assert!(out.block.is_none());
    assert!(out.delivered.is_empty());
    let Some(record) = out.record else {
        bail!("expected a record")
    };
    assert_eq!(record.resolution, SESSION_CURRENT);
    assert_eq!(record.thread_slug.as_deref(), Some("alpha"));
    assert!(record.card_text.is_none());
    Ok(())
}

#[test]
fn supply_after_other_session_entry_sends_card() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![written(
        "alpha",
        me,
        &[(me, 5), (another_session(), 6)],
    )]);
    let out = supply(&snap, &request(me, Some("continue")));
    assert!(out.block.is_some());
    let given: Vec<_> = out.delivered.iter().map(|(i, m)| (*i, m.number)).collect();
    assert_eq!(given, [(Item::Card(1), Some(6))]);
    assert_eq!(out.record.map(|r| r.resolution), Some("one"));
    Ok(())
}

#[test]
fn supply_card_already_received_declines_session_current() -> Result<()> {
    let me = a_session();
    let snap = snapshot(vec![written("alpha", me, &[(another_session(), 6)])]);
    let first = supply(&snap, &request(me, Some("continue")));
    cards_supplied(ME, &first.delivered, None);
    let out = supply(&snap, &request(me, Some("continue")));
    assert!(first.block.is_some() && out.block.is_none());
    assert_eq!(out.record.map(|r| r.resolution), Some(SESSION_CURRENT));
    Ok(())
}

#[test]
fn supply_promise_only_change_declines_session_current() -> Result<()> {
    let me = a_session();
    let before = snapshot(vec![written("alpha", me, &[(another_session(), 6)])]);
    let first = supply(&before, &request(me, Some("continue")));
    assert_eq!(first.delivered.len(), 1);
    cards_supplied(ME, &first.delivered, None);
    let mut changed = written("alpha", me, &[(another_session(), 6)]);
    changed.text = Arc::from("Work thread `alpha` card text\nOpen promises: a new one");
    changed.content_hash = "hash-alpha-promise".to_owned();
    let after = snapshot(vec![changed]);
    let second = supply(&after, &request(me, Some("continue")));
    assert!(second.block.is_none());
    assert_eq!(second.record.map(|r| r.resolution), Some(SESSION_CURRENT));
    Ok(())
}

#[test]
fn supply_several_keeps_only_threads_with_news() -> Result<()> {
    let me = a_session();
    let mut beta = written("beta", me, &[(another_session(), 2)]);
    beta.thread_id = 2;
    let snap = snapshot(vec![written("alpha", me, &[(me, 5)]), beta]);
    let out = supply(&snap, &request(me, Some("where are we")));
    let Some(block) = out.block else {
        bail!("expected a block")
    };
    assert!(block.text.contains("[thread:beta]"));
    assert!(!block.text.contains("[thread:alpha]"));
    let given: Vec<_> = out.delivered.iter().map(|(item, _)| *item).collect();
    assert_eq!(given, [Item::CardLine(2)]);
    Ok(())
}
