use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::collections::HashMap;
use std::sync::Arc;

use super::goal_end::goal_end;
use super::resolve::ThreadFacts;
use super::snapshot::{KeeperCache, KeeperSnapshot, ProjectThreads, ThreadEntry, ThreadLog};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::work_threads::WorkThreadError;
use crate::store::persistence::work_threads::cards::OpenCardRow;

pub async fn refresh(
    persist: &PersistHandle,
    cache: &KeeperCache,
) -> Result<bool, WorkThreadError> {
    let generation = persist.launch().thread_cards_generation().await?;
    if cache.load().generation == generation && cache.load().loaded {
        return Ok(false);
    }
    let rows = persist.launch().open_thread_cards().await?;
    let closed = persist.launch().closed_thread_slugs().await?;
    cache.store(Arc::new(build(generation, rows, closed)));
    Ok(true)
}

pub fn build(
    generation: i64,
    rows: Vec<OpenCardRow>,
    closed: Vec<(i64, String)>,
) -> KeeperSnapshot {
    let mut projects: HashMap<i64, ProjectThreads> = HashMap::new();
    for (project_id, slug) in closed {
        projects.entry(project_id).or_default().closed.push(slug);
    }
    for row in rows {
        projects
            .entry(row.project_id)
            .or_default()
            .threads
            .push(entry(row));
    }
    KeeperSnapshot {
        generation,
        projects: projects
            .into_iter()
            .map(|(id, threads)| (id, Arc::new(threads)))
            .collect(),
        loaded: true,
    }
}

fn entry(row: OpenCardRow) -> ThreadEntry {
    let goal_ends_at = goal_end(&row.goal, row.last_checkpoint_at);
    ThreadEntry {
        thread_id: row.thread_id,
        facts: ThreadFacts {
            slug: row.slug,
            title: row.title,
            goal: row.goal,
            goal_ends_at,
            status: row.status,
            branch: row.branch,
            worktree: row.worktree,
            last_session_uuid: row.last_session_uuid,
            last_checkpoint_at: row.last_checkpoint_at,
            linked_sessions: row.linked_sessions.into_iter().collect(),
            checkout_dirs: row.checkout_dirs.into_iter().collect(),
        },
        text: Arc::from(row.text.as_str()),
        content_hash: row.content_hash,
        stale_text: row.stale_text.as_deref().map(Arc::from),
        state_at: row.state_at,
        log: ThreadLog {
            latest_ord: row.latest_ord,
            writer_ords: row
                .writer_sessions
                .into_iter()
                .zip(row.writer_ords)
                .collect(),
            unattributed_ord: row.unattributed_ord,
        },
    }
}

#[cfg(test)]
#[path = "refresh_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "checkout_db_tests.rs"]
mod checkout_db_tests;
