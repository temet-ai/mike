use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{Duration as Span, Utc};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::model::{Model, Script};
use super::scene::{Scene, author, command, two_sessions, waiting};
use super::{events, quick, stop, wait_for};
use crate::change_record::ChangeKind;
use crate::change_record::placed::Placed;
use crate::change_record::watch::asker::{Asker, Pass};
use crate::change_record::watch::author_ref::{Moved, worktrees};
use crate::change_record::watch::naming::Namer;
use crate::change_record::watch::record::{Burst, Changed, Moment, Unnamed, Windows};
use crate::change_record::watch::{Checkout, Decide, Git, WatchStats, start_with};
use crate::store::persistence::change_record::author_questions::NewAuthorQuestion;
use crate::store::persistence::fleet_repo::FleetPersist as _;

fn nobody() -> Decide {
    Arc::new(|| None)
}

fn unknown() -> (String, Option<i64>) {
    ("unknown".to_owned(), None)
}

#[tokio::test]
async fn open_questions_end_as_unknown_when_the_point_is_switched_off() -> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script::picking(scene.editor)).await;
    let decide = model.decide(&scene.db.persist)?;
    scene.files_changed(&["src/a.txt"], decide.clone()).await?;
    assert_eq!(scene.authors().await?, [waiting()]);
    let now = Utc::now();
    let mut off = Asker::new(scene.db.persist.clone(), nobody());
    assert_eq!(off.pass(now).await?, Pass::Through);
    assert_eq!(scene.authors().await?, [unknown()]);
    let mut on_again = Asker::new(scene.db.persist.clone(), decide);
    on_again.pass(now + Span::hours(1)).await?;
    assert!(model.asked().await?.is_empty());
    scene.finish().await
}

#[tokio::test]
async fn changes_a_stopped_mike_left_pending_are_named_when_the_checkout_is_watched_again()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(2).await? else {
        return Ok(());
    };
    let path = "src/a.txt";
    command(&scene.db, scene.editor, "sed -i s/a/b/ src/a.txt", scene.at).await?;
    let windows = Windows::of_files(scene.at, Span::seconds(2), Span::seconds(30));
    let moment = Moment {
        windows,
        placed: Placed::default(),
        machine: scene.db.persist.host_machine(),
    };
    let naming = moment.naming();
    let detail = json!({"author": "pending", "naming": naming});
    let left = scene.event(ChangeKind::ShellChange, path, detail);
    let finished = scene.event(ChangeKind::ShellChange, path, json!({"author": "unknown"}));
    scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[left, finished])
        .await?;
    let editor = scene.editor;
    let Scene { repo, db, .. } = scene;
    let checkout = Checkout {
        root: repo.root.clone(),
        project_id: db.project_id,
    };
    let token = CancellationToken::new();
    let running = start_with(db.persist.clone(), checkout, quick(true), nobody(), token);
    let all = wait_for(
        &db,
        &repo.root,
        "the author of the change left over",
        |all| all.iter().all(|e| e.detail["author"] != "pending"),
    )
    .await?;
    assert_eq!(author(&all[0]), by_shell(editor));
    assert!(all[0].detail.get("naming").is_none());
    assert_eq!(author(&all[1]), unknown(), "a finished look stays finished");
    stop(running, db).await
}

#[tokio::test]
async fn a_burst_whose_query_failed_is_looked_at_again() -> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let pending = json!({"author": "pending"});
    let change = scene.event(ChangeKind::ShellChange, "src/a.txt", pending);
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[change])
        .await?;
    let pool = scene.db.persist.pool();
    sqlx::query("ALTER TABLE tools.uses RENAME TO uses_away")
        .execute(pool)
        .await?;
    let (send, bursts) = mpsc::unbounded_channel();
    let stats = Arc::new(WatchStats::default());
    let namer = Namer::new(
        scene.db.persist.clone(),
        &scene.repo.root,
        nobody(),
        stats.clone(),
        Duration::from_millis(20),
        bursts,
    );
    send.send(Burst {
        windows: Windows::of_files(scene.at, Span::seconds(2), Span::seconds(30)),
        placed: Placed::default(),
        changes: vec![Unnamed {
            id: ids[0],
            change: Changed::File {
                path: "src/a.txt".to_owned(),
                before_sha: None,
                after_sha: None,
            },
            owner: None,
        }],
    })?;
    let stopped = CancellationToken::new();
    let naming = tokio::spawn(namer.run(stopped.clone()));
    while stats.authors_named.load(Ordering::Acquire) == 0 {
        anyhow::ensure!(!naming.is_finished(), "the naming task ended");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(scene.authors().await?, [("pending".to_owned(), None)]);
    sqlx::query("ALTER TABLE tools.uses_away RENAME TO uses")
        .execute(pool)
        .await?;
    wait_for(&scene.db, &scene.repo.root, "the second try", |all| {
        all.iter().all(|e| e.detail["author"] == "unknown")
    })
    .await?;
    stopped.cancel();
    naming.await?;
    scene.finish().await
}

async fn push_seen_in(scene: &Scene, root: &str, tip: &str, decide: Decide) -> anyhow::Result<()> {
    let detail = json!({"author": "pending", "ref": "origin/main", "new": tip});
    let mut push = scene.event(ChangeKind::Push, "src/a.txt", detail);
    push.checkout = root.to_owned();
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[push])
        .await?;
    let change = Changed::Ref {
        kind: ChangeKind::Push,
        seat: None,
        moved: Moved::Remote {
            tip: tip.to_owned(),
        },
        worktrees: worktrees(&scene.repo.git).await.map(Arc::new),
    };
    let burst = Burst {
        windows: Windows::of_refs(scene.at, Span::seconds(2)),
        placed: Placed::default(),
        changes: vec![Unnamed {
            id: ids[0],
            change,
            owner: None,
        }],
    };
    scene.named_by_code(root, burst, decide).await
}

async fn head(git: &Git) -> anyhow::Result<String> {
    let raw = git.run(&["rev-parse", "HEAD"]).await?;
    Ok(String::from_utf8(raw)?.trim().to_owned())
}

async fn commit(git: &Git) -> anyhow::Result<()> {
    git.run(&["commit", "-q", "--allow-empty", "-m", "more"])
        .await?;
    Ok(())
}

fn by_shell(session: i64) -> (String, Option<i64>) {
    ("shell".to_owned(), Some(session))
}

async fn side_worktree(scene: &Scene) -> anyhow::Result<String> {
    let tree = format!("{}/.claude/worktrees/side", scene.repo.root);
    scene
        .repo
        .git(&["worktree", "add", "-q", "-b", "side", &tree])
        .await?;
    Ok(tree)
}

#[tokio::test]
async fn a_push_an_earlier_mike_left_waiting_is_not_named_by_the_worktrees_of_today()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(3).await? else {
        return Ok(());
    };
    side_worktree(&scene).await?;
    command(&scene.db, scene.editor, "git push -q origin main", scene.at).await?;
    let tip = head(&scene.repo.git).await?;
    let detail = json!({"author": "pending", "ref": "origin/main", "new": tip});
    let push = scene.event(ChangeKind::Push, "src/a.txt", detail);
    let fleet = scene.db.persist.fleet();
    let ids = fleet.insert_change_events(&[push]).await?;
    let left = json!({"author": "unanswered", "candidates": [scene.editor, scene.other]});
    fleet
        .mark_change_unanswered(&NewAuthorQuestion {
            change_event_id: ids[0],
            kind: ChangeKind::Push,
            detail: &left,
            machine: scene.db.persist.host_machine().unwrap_or_default(),
            edits_from: scene.at - Span::seconds(2),
            shells_from: scene.at - Span::seconds(2),
            changed_at: scene.at,
            ask_after: scene.at,
        })
        .await?;
    assert_eq!(scene.authors().await?, [waiting()]);
    commit(&scene.repo.git).await?;
    let model = Model::with(Script::picking(scene.editor)).await;
    let mut asker = Asker::new(scene.db.persist.clone(), model.decide(&scene.db.persist)?);
    asker.pass(Utc::now()).await?;
    assert_eq!(
        scene.authors().await?,
        [unknown()],
        "only the side holds it now"
    );
    assert!(model.asked().await?.is_empty());
    scene.finish().await
}

#[tokio::test]
async fn a_push_seen_in_another_worktree_is_by_the_command_where_the_tip_was() -> anyhow::Result<()>
{
    let Some(scene) = two_sessions(3).await? else {
        return Ok(());
    };
    let tree = side_worktree(&scene).await?;
    commit(&scene.repo.git).await?;
    command(&scene.db, scene.other, "git push -q origin main", scene.at).await?;
    let model = Model::with(Script::picking(scene.editor)).await;
    let decide = model.decide(&scene.db.persist)?;
    let tip = head(&scene.repo.git).await?;
    push_seen_in(&scene, &tree, &tip, decide).await?;
    let all = events(&scene.db, &tree).await?;
    assert_eq!(author(&all[0]), by_shell(scene.other));
    assert_eq!(all[0].kind, ChangeKind::Push);
    scene.finish().await
}

#[tokio::test]
async fn a_push_that_two_sessions_could_have_made_has_no_author_and_no_question()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(3).await? else {
        return Ok(());
    };
    for one in [scene.editor, scene.other] {
        command(&scene.db, one, "git push -q origin main", scene.at).await?;
    }
    let model = Model::with(Script::picking(scene.other)).await;
    let decide = model.decide(&scene.db.persist)?;
    let tip = head(&scene.repo.git).await?;
    push_seen_in(&scene, &scene.repo.root, &tip, decide.clone()).await?;
    assert_eq!(scene.authors().await?, [unknown()]);
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    asker.pass(Utc::now()).await?;
    assert_eq!(scene.authors().await?, [unknown()]);
    assert!(model.asked().await?.is_empty());
    scene.finish().await
}
