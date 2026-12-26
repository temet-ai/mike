use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{DateTime, Duration as Span, Utc};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::model::{Model, Script};
use super::{Db, Repo, db, events, quick, repo, stop, wait_for, with_path};
use crate::change_record::watch::asker::{Asker, Pass};
use crate::change_record::watch::author_ref::Moved;
use crate::change_record::watch::naming::Namer;
use crate::change_record::watch::record::{Burst, Changed, Unnamed, Windows};
use crate::change_record::watch::{Checkout, Decide, Git, WatchStats, start_with};
use crate::change_record::{ChangeEvent, ChangeKind, NewChangeEvent};
use crate::store::persistence::change_record::test_seed::{
    ToolUse, request, response, session, tool_result, tool_use_with_input,
};
use crate::store::persistence::fleet_repo::FleetPersist as _;

struct Scene {
    repo: Repo,
    db: Db,
    editor: i64,
    other: i64,
    at: DateTime<Utc>,
}

async fn command(db: &Db, session_id: i64, text: &str, at: DateTime<Utc>) -> anyhow::Result<()> {
    let (id, request_id) = running_command(db, session_id, text, at).await?;
    let ended = at + Span::seconds(1);
    tool_result(db.persist.pool(), id, request_id, session_id, ended).await
}

async fn running_command(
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

async fn two_idle_sessions(hours_ago: i64) -> anyhow::Result<Option<Scene>> {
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

async fn two_sessions(hours_ago: i64) -> anyhow::Result<Option<Scene>> {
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
    fn event(&self, kind: ChangeKind, path: &str, detail: Value) -> NewChangeEvent {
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

    async fn named_by_code(&self, burst: Burst, decide: Decide) -> anyhow::Result<()> {
        let (send, bursts) = mpsc::unbounded_channel();
        let stopped = CancellationToken::new();
        let stats = Arc::new(WatchStats::default());
        let namer = Namer::new(
            self.db.persist.clone(),
            &self.repo.root,
            decide,
            stats,
            Duration::ZERO,
            bursts,
        );
        send.send(burst)?;
        let naming = tokio::spawn(namer.run(stopped.clone()));
        wait_for(&self.db, &self.repo.root, "the look by code", |all| {
            all.iter().all(|e| e.detail["author"] != "pending")
        })
        .await?;
        stopped.cancel();
        naming.await?;
        Ok(())
    }

    async fn files_changed(&self, paths: &[&str], decide: Decide) -> anyhow::Result<()> {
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
            })
            .collect();
        let windows = Windows::of_files(self.at, Span::seconds(2), Span::seconds(30));
        self.named_by_code(Burst { windows, changes }, decide).await
    }

    async fn authors(&self) -> anyhow::Result<Vec<(String, Option<i64>)>> {
        let all = events(&self.db, &self.repo.root).await?;
        Ok(all.iter().map(author).collect())
    }

    async fn finish(self) -> anyhow::Result<()> {
        self.db.persist.pool().close().await;
        self.db.db.cleanup().await
    }
}

fn author(event: &ChangeEvent) -> (String, Option<i64>) {
    let named = event.detail["author"].as_str().unwrap_or_default();
    (named.to_owned(), event.session_id)
}

fn waiting() -> (String, Option<i64>) {
    ("unanswered".to_owned(), None)
}

fn by(session: i64) -> (String, Option<i64>) {
    ("jev".to_owned(), Some(session))
}

#[tokio::test]
async fn a_change_the_model_had_no_answer_for_is_named_hours_later_with_its_own_window()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(20).await? else {
        return Ok(());
    };
    let model = Model::with(Script::picking(scene.other)).await;
    model.goes_down();
    let decide = model.decide(&scene.db.persist)?;
    scene.files_changed(&["src/a.txt"], decide.clone()).await?;
    assert_eq!(scene.authors().await?, [waiting()]);

    let now = Utc::now();
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    assert_eq!(asker.pass(now).await?, Pass::NoModel);
    assert_eq!(scene.authors().await?, [waiting()]);
    let unheard = model.asked().await?;

    let late = session(
        scene.db.persist.pool(),
        scene.db.project_id,
        Some(&scene.repo.root),
    )
    .await?;
    command(&scene.db, late, "sed -i s/a/b/ src/a.txt", now).await?;
    model.answers_again();
    let restarted = scene.db.db.persist().await?;
    let mut asker = Asker::new(restarted.clone(), model.decide(&restarted)?);
    let later = now + Span::minutes(6);
    assert_eq!(asker.pass(later).await?, Pass::Through);
    assert_eq!(scene.authors().await?, [by(scene.other)]);
    let asked = model.asked().await?;
    assert_eq!(asked.last(), unheard.first(), "the same facts, hours later");

    asker.pass(later + Span::hours(1)).await?;
    assert_eq!(
        model.asked().await?.len(),
        asked.len(),
        "a named author is not asked about again"
    );
    restarted.pool().close().await;
    scene.finish().await
}

#[tokio::test]
async fn files_of_one_burst_are_one_call_and_a_refused_one_stays_open_alone() -> anyhow::Result<()>
{
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script {
        refuses: Some("src/b.txt"),
        ..Script::picking(scene.editor)
    })
    .await;
    let decide = model.decide(&scene.db.persist)?;
    let paths = ["src/a.txt", "src/b.txt", "src/c.txt"];
    scene.files_changed(&paths, decide.clone()).await?;
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    let now = Utc::now();
    assert_eq!(asker.pass(now).await?, Pass::Through);
    let asked = model.asked().await?;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["changed_files"], json!(paths));
    let named = by(scene.editor);
    assert_eq!(
        scene.authors().await?,
        [named.clone(), waiting(), named.clone()]
    );

    let willing = Model::with(Script::picking(scene.editor)).await;
    let mut asker = Asker::new(scene.db.persist.clone(), willing.decide(&scene.db.persist)?);
    asker.pass(now + Span::minutes(2)).await?;
    assert_eq!(
        scene.authors().await?,
        [named.clone(), named.clone(), named]
    );
    let again = willing.asked().await?;
    assert_eq!(again.len(), 1);
    assert_eq!(again[0]["changed_file"], "src/b.txt");
    scene.finish().await
}

#[tokio::test]
async fn a_file_left_out_of_a_joined_answer_does_not_hold_up_the_others() -> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script {
        leaves_out: Some("src/b.txt"),
        ..Script::picking(scene.editor)
    })
    .await;
    let decide = model.decide(&scene.db.persist)?;
    let paths = ["src/a.txt", "src/b.txt", "src/c.txt"];
    scene.files_changed(&paths, decide.clone()).await?;
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    assert_eq!(asker.pass(Utc::now()).await?, Pass::Through);
    let named = by(scene.editor);
    assert_eq!(scene.authors().await?, [named.clone(), waiting(), named]);
    scene.finish().await
}

#[tokio::test]
async fn files_too_many_for_the_time_limit_of_a_call_are_asked_about_one_at_a_time()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script {
        per_question: Duration::from_millis(100),
        ..Script::picking(scene.editor)
    })
    .await;
    let decide = model.decide_within(&scene.db.persist, 450)?;
    let paths = ["src/a.txt", "src/b.txt", "src/c.txt"];
    scene.files_changed(&paths, decide.clone()).await?;
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    assert_eq!(asker.pass(Utc::now()).await?, Pass::Through);
    let named = by(scene.editor);
    assert_eq!(
        scene.authors().await?,
        [named.clone(), named.clone(), named]
    );
    assert_eq!(model.asked().await?.len(), 4);
    scene.finish().await
}

#[tokio::test]
async fn a_push_that_waited_is_settled_by_the_model_and_not_by_todays_worktrees()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(3).await? else {
        return Ok(());
    };
    let tree = format!("{}/.claude/worktrees/side", scene.repo.root);
    scene
        .repo
        .git(&["worktree", "add", "-q", "-b", "side", &tree])
        .await?;
    let pull = format!("cd {tree} && git pull -q");
    command(&scene.db, scene.editor, "git push -q origin main", scene.at).await?;
    command(&scene.db, scene.other, &pull, scene.at).await?;
    let model = Model::with(Script::picking(scene.editor)).await;
    model.goes_down();
    let decide = model.decide(&scene.db.persist)?;
    let detail = json!({"author": "pending", "ref": "origin/main", "new": "7c50"});
    let push = scene.event(ChangeKind::Push, "src/a.txt", detail);
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[push])
        .await?;
    let changes = ids
        .into_iter()
        .map(|id| Unnamed {
            id,
            change: Changed::Ref {
                kind: ChangeKind::Push,
                seat: None,
                moved: Moved::Remote { tip: "7c50".into() },
                marked: Vec::new(),
            },
        })
        .collect();
    let windows = Windows::of_refs(scene.at, Span::seconds(2));
    scene
        .named_by_code(Burst { windows, changes }, decide.clone())
        .await?;
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    let now = Utc::now();
    assert_eq!(asker.pass(now).await?, Pass::NoModel);
    assert_eq!(scene.authors().await?, [waiting()]);
    let git = Git::new(tree);
    git.run(&["commit", "-q", "--allow-empty", "-m", "pushed"])
        .await?;
    let tip = String::from_utf8(git.run(&["rev-parse", "HEAD"]).await?)?;
    sqlx::query("UPDATE workspace.change_events SET detail = detail || $1")
        .bind(json!({"new": tip.trim()}))
        .execute(scene.db.persist.pool())
        .await?;
    model.answers_again();
    asker.pass(now + Span::minutes(6)).await?;
    let all = events(&scene.db, &scene.repo.root).await?;
    assert_eq!(author(&all[0]), by(scene.editor));
    assert_eq!(all[0].kind, ChangeKind::Push);
    scene.finish().await
}

#[tokio::test]
async fn sessions_whose_calls_ran_only_after_the_change_are_not_asked_about() -> anyhow::Result<()>
{
    let Some(scene) = two_idle_sessions(1).await? else {
        return Ok(());
    };
    let path = scene.repo.git.absolute("src/a.txt");
    let path = path.to_string_lossy();
    let pool = scene.db.persist.pool();
    for one in [scene.editor, scene.other] {
        let sent = scene.at - Span::seconds(1);
        let request_id = request(pool, one, scene.db.project_id, sent).await?;
        response(pool, request_id, scene.at + Span::seconds(5)).await?;
        let edit = ToolUse {
            session_id: one,
            request_id,
            name: "Write",
            file_path: Some(&path),
            at: sent,
        };
        tool_use_with_input(pool, &edit, &json!({"content": "x"})).await?;
    }
    let model = Model::with(Script::picking(scene.editor)).await;
    let decide = model.decide(&scene.db.persist)?;
    scene.files_changed(&["src/a.txt"], decide.clone()).await?;
    let all = events(&scene.db, &scene.repo.root).await?;
    assert_eq!(all[0].detail["author"], "unknown");
    let both = json!([scene.editor, scene.other]);
    assert_eq!(all[0].detail["candidates"], both);
    Asker::new(scene.db.persist.clone(), decide)
        .pass(Utc::now())
        .await?;
    assert!(model.asked().await?.is_empty());
    scene.finish().await
}

#[tokio::test]
async fn a_change_is_unknown_and_not_asked_about_while_the_point_is_off() -> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    scene
        .files_changed(&["src/a.txt"], Arc::new(|| None))
        .await?;
    assert_eq!(scene.authors().await?, [("unknown".to_owned(), None)]);
    let model = Model::with(Script::picking(scene.editor)).await;
    let decide = model.decide(&scene.db.persist)?;
    Asker::new(scene.db.persist.clone(), decide)
        .pass(Utc::now())
        .await?;
    assert!(model.asked().await?.is_empty());
    scene.finish().await
}

#[tokio::test]
async fn the_watcher_records_the_next_file_while_the_model_is_still_thinking() -> anyhow::Result<()>
{
    let Some(scene) = two_sessions(0).await? else {
        return Ok(());
    };
    let Scene {
        repo,
        db,
        editor,
        other,
        ..
    } = scene;
    let fmt = format!("cd {} && fmt", repo.root);
    for one in [editor, other] {
        running_command(&db, one, &fmt, Utc::now()).await?;
    }
    let model = Model::with(Script {
        delay: Duration::from_secs(25),
        ..Script::picking(editor)
    })
    .await;
    let decide = model.decide(&db.persist)?;
    let running = start_with(
        db.persist.clone(),
        Checkout {
            root: repo.root.clone(),
            project_id: db.project_id,
        },
        quick(true),
        decide.clone(),
        CancellationToken::new(),
    );
    while !running.stats.ready.load(Ordering::Acquire) {
        anyhow::ensure!(!running.handle.is_finished(), "the watcher ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let marked = |all: &[ChangeEvent], path: &str| {
        with_path(all, path)
            .iter()
            .any(|e| e.detail["author"] == "unanswered")
    };
    repo.write("src/first.txt", "one")?;
    wait_for(&db, &repo.root, "the first mark", |all| {
        marked(all, "src/first.txt")
    })
    .await?;
    let mut asker = Asker::new(db.persist.clone(), decide);
    let asking = tokio::spawn(async move { asker.pass(Utc::now() + Span::minutes(1)).await });
    while model.asked().await?.is_empty() {
        anyhow::ensure!(!asking.is_finished(), "nothing was asked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    repo.write("src/second.txt", "two")?;
    let seen = wait_for(&db, &repo.root, "the second mark", |all| {
        marked(all, "src/second.txt")
    })
    .await?;
    assert!(!asking.is_finished(), "the model has not answered yet");
    assert!(marked(&seen, "src/first.txt"));
    asking.abort();
    stop(running, db).await
}
