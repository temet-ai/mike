use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as Span, Utc};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{Db, Repo, db, events, repo, wait_for};
use crate::change_record::placed::Placed;
use crate::change_record::watch::naming::Namer;
use crate::change_record::watch::record::{Burst, Changed, Unnamed, Windows};
use crate::change_record::watch::{Decide, WatchStats};
use crate::change_record::{ChangeEvent, ChangeKind, NewChangeEvent};
use crate::store::persistence::change_record::test_seed::{
    ToolUse, request, response, session, tool_result, tool_use_with_input,
};
use crate::store::persistence::fleet_repo::FleetPersist as _;

pub struct Scene {
    pub repo: Repo,
    pub db: Db,
    pub editor: i64,
    pub other: i64,
    pub at: DateTime<Utc>,
}

pub async fn command(
    db: &Db,
    session_id: i64,
    text: &str,
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let (id, request_id) = running_command(db, session_id, text, at).await?;
    let ended = at + Span::seconds(1);
    tool_result(db.persist.pool(), id, request_id, session_id, ended).await
}

pub async fn running_command(
    db: &Db,
    session_id: i64,
    text: &str,
    at: DateTime<Utc>,
) -> anyhow::Result<(i64, i64)> {
    let pool = db.persist.pool();
    let started = at - Span::seconds(1);
    let request_id = request(pool, session_id, db.project_id, started).await?;
    response(pool, request_id, started).await?;
    let use_ = ToolUse {
        session_id,
        request_id,
        name: "Bash",
        file_path: None,
        at: started,
    };
    let id = tool_use_with_input(pool, &use_, &json!({"command": text})).await?;
    Ok((id, request_id))
}

pub async fn two_idle_sessions(hours_ago: i64) -> anyhow::Result<Option<Scene>> {
    let repo = repo().await?;
    let Some(db) = db(&repo.root).await? else {
        return Ok(None);
    };
    let editor = session(db.persist.pool(), db.project_id, Some(&repo.root)).await?;
    let other = session(db.persist.pool(), db.project_id, Some(&repo.root)).await?;
    let at = Utc::now() - Span::hours(hours_ago);
    Ok(Some(Scene {
        repo,
        db,
        editor,
        other,
        at,
    }))
}

pub async fn two_sessions(hours_ago: i64) -> anyhow::Result<Option<Scene>> {
    let Some(scene) = two_idle_sessions(hours_ago).await? else {
        return Ok(None);
    };
    let fmt = format!("cd {} && fmt", scene.repo.root);
    for one in [scene.editor, scene.other] {
        command(&scene.db, one, &fmt, scene.at).await?;
    }
    Ok(Some(scene))
}

impl Scene {
    pub fn event(&self, kind: ChangeKind, path: &str, detail: Value) -> NewChangeEvent {
        NewChangeEvent {
            project_id: self.db.project_id,
            checkout: self.repo.root.clone(),
            at: self.at,
            kind,
            session_id: None,
            run_id: None,
            task: None,
            paths: vec![path.to_owned()],
            subject: format!("modified {path}"),
            detail,
            before_sha: None,
            after_sha: None,
        }
    }

    pub async fn named_by_code(
        &self,
        root: &str,
        burst: Burst,
        decide: Decide,
    ) -> anyhow::Result<()> {
        let (send, bursts) = mpsc::unbounded_channel();
        let stopped = CancellationToken::new();
        let stats = Arc::new(WatchStats::default());
        let namer = Namer::new(
            self.db.persist.clone(),
            root,
            decide,
            stats,
            Duration::ZERO,
            bursts,
        );
        send.send(burst)?;
        let naming = tokio::spawn(namer.run(stopped.clone()));
        wait_for(&self.db, root, "the look by code", |all| {
            all.iter().all(|e| e.detail["author"] != "pending")
        })
        .await?;
        stopped.cancel();
        naming.await?;
        Ok(())
    }

    pub async fn files_changed(&self, paths: &[&str], decide: Decide) -> anyhow::Result<()> {
        let pending = json!({"author": "pending"});
        let new: Vec<NewChangeEvent> = paths
            .iter()
            .map(|path| self.event(ChangeKind::ShellChange, path, pending.clone()))
            .collect();
        let ids = self.db.persist.fleet().insert_change_events(&new).await?;
        let changes = ids
            .into_iter()
            .zip(paths)
            .map(|(id, path)| Unnamed {
                id,
                change: Changed::File {
                    path: (*path).to_owned(),
                    before_sha: None,
                    after_sha: None,
                },
                marked: None,
                owner: None,
            })
            .collect();
        let windows = Windows::of_files(self.at, Span::seconds(2), Span::seconds(30));
        let burst = Burst {
            windows,
            placed: Placed::default(),
            changes,
        };
        self.named_by_code(&self.repo.root, burst, decide).await
    }

    pub async fn authors(&self) -> anyhow::Result<Vec<(String, Option<i64>)>> {
        let all = events(&self.db, &self.repo.root).await?;
        Ok(all.iter().map(author).collect())
    }

    pub async fn finish(self) -> anyhow::Result<()> {
        self.db.persist.pool().close().await;
        self.db.db.cleanup().await
    }
}

pub fn author(event: &ChangeEvent) -> (String, Option<i64>) {
    let named = event.detail["author"].as_str().unwrap_or_default();
    (named.to_owned(), event.session_id)
}

pub fn waiting() -> (String, Option<i64>) {
    ("unanswered".to_owned(), None)
}

pub fn by(session: i64) -> (String, Option<i64>) {
    ("jev".to_owned(), Some(session))
}
