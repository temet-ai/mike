use chrono::{Duration as Span, Utc};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::model::{Model, Script};
use super::scene::{Scene, author, by, command, running_command, two_idle_sessions, two_sessions};
use super::{events, quick, stop, wait_for};
use crate::change_record::watch::asker::Asker;
use crate::change_record::watch::{Checkout, Decide, Running, start_with};
use crate::change_record::{ChangeEvent, ChangeKind, NewChangeEvent};
use crate::store::persistence::change_record::author_questions::NewAuthorQuestion;
use crate::store::persistence::fleet_repo::FleetPersist as _;

fn nobody() -> Decide {
    std::sync::Arc::new(|| None)
}

fn unknown() -> (String, Option<i64>) {
    ("unknown".to_owned(), None)
}

fn by_shell(session: i64) -> (String, Option<i64>) {
    ("shell".to_owned(), Some(session))
}

fn watch(scene: &Scene, decide: Decide) -> Running {
    let checkout = Checkout {
        root: scene.repo.root.clone(),
        project_id: scene.db.project_id,
    };
    let token = CancellationToken::new();
    start_with(
        scene.db.persist.clone(),
        checkout,
        quick(true),
        decide,
        token,
    )
}

async fn watched_until(
    scene: &Scene,
    left: &[NewChangeEvent],
    done: impl Fn(&[ChangeEvent]) -> bool,
) -> anyhow::Result<Vec<ChangeEvent>> {
    let fleet = scene.db.persist.fleet();
    fleet.insert_change_events(left).await?;
    let running = watch(scene, nobody());
    let all = wait_for(&scene.db, &scene.repo.root, "the changes left over", done).await?;
    running.token.cancel();
    running.handle.await?;
    Ok(all)
}

#[tokio::test]
async fn a_change_another_machine_recorded_at_the_same_path_is_left_to_that_machine()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(2).await? else {
        return Ok(());
    };
    let path = "src/a.txt";
    command(&scene.db, scene.editor, "sed -i s/a/b/ src/a.txt", scene.at).await?;
    let recorded_by = |machine: Option<Uuid>| {
        let naming = json!({"looked_back_ms": 2000, "seat": null, "machine": machine});
        let detail = json!({"author": "pending", "naming": naming});
        scene.event(ChangeKind::ShellChange, path, detail)
    };
    let left = [
        recorded_by(Some(Uuid::new_v4())),
        recorded_by(scene.db.persist.host_machine()),
    ];
    let own_named = |all: &[ChangeEvent]| all[1].detail["author"] != "pending";
    let all = watched_until(&scene, &left, own_named).await?;
    assert_eq!(author(&all[0]), ("pending".to_owned(), None));
    assert_eq!(author(&all[1]), by_shell(scene.editor));
    scene.finish().await
}

#[tokio::test]
async fn an_author_that_is_already_proven_is_not_marked_as_unanswered() -> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(1).await? else {
        return Ok(());
    };
    let proven = json!({"author": "tool_call"});
    let mut change = scene.event(ChangeKind::Edit, "src/a.txt", proven);
    change.session_id = Some(scene.editor);
    let fleet = scene.db.persist.fleet();
    let ids = fleet.insert_change_events(&[change]).await?;
    let machine = scene.db.persist.host_machine().unwrap_or_default();
    fleet
        .mark_change_unanswered(&NewAuthorQuestion {
            change_event_id: ids[0],
            kind: ChangeKind::ShellChange,
            detail: &json!({"author": "unanswered", "candidates": [scene.editor, scene.other]}),
            machine,
            edits_from: scene.at,
            shells_from: scene.at,
            changed_at: scene.at,
            ref_home: None,
            ask_after: scene.at,
        })
        .await?;
    let named = ("tool_call".to_owned(), Some(scene.editor));
    assert_eq!(scene.authors().await?, [named]);
    let open = fleet.changes_to_ask_about(machine, Utc::now()).await?;
    assert!(open.is_empty(), "{open:?}");
    scene.finish().await
}

#[tokio::test]
async fn a_push_taken_up_after_a_restart_is_judged_by_the_worktrees_of_its_own_time()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(3).await? else {
        return Ok(());
    };
    let repo = &scene.repo;
    let tree = format!("{}/.claude/worktrees/side", repo.root);
    repo.git(&["worktree", "add", "-q", "-b", "side", &tree])
        .await?;
    let pull = format!("cd {tree} && git pull -q");
    command(&scene.db, scene.editor, "git push -q origin main", scene.at).await?;
    command(&scene.db, scene.other, &pull, scene.at).await?;
    let tip = repo.git(&["rev-parse", "HEAD"]).await?;
    repo.git(&["commit", "-q", "--allow-empty", "-m", "more"])
        .await?;
    let held = |main: &str, side: &str| {
        json!([
            {"path": repo.root, "head": main, "branch": "main"},
            {"path": tree, "head": side, "branch": "side"},
        ])
    };
    let push = |worktrees: Value| {
        let naming = json!({
            "looked_back_ms": 2000,
            "seat": null,
            "machine": scene.db.persist.host_machine(),
            "worktrees": worktrees,
        });
        let detail =
            json!({"author": "pending", "ref": "origin/main", "new": tip, "naming": naming});
        scene.event(ChangeKind::Push, "src/a.txt", detail)
    };
    let left = [
        push(held(&tip, &tip)),
        push(Value::Null),
        push(held(&tip, "older")),
    ];
    let all = watched_until(&scene, &left, |all| {
        all.iter().all(|e| e.detail["author"] != "pending")
    })
    .await?;
    assert_eq!(author(&all[0]), unknown(), "both worktrees held the tip");
    assert_eq!(author(&all[1]), unknown(), "nothing says which one held it");
    assert_eq!(author(&all[2]), by_shell(scene.editor));
    assert!(all.iter().all(|e| e.detail.get("naming").is_none()));
    scene.finish().await
}

#[tokio::test]
async fn a_session_that_moved_since_the_change_is_still_one_of_its_possible_authors()
-> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(0).await? else {
        return Ok(());
    };
    for one in [scene.editor, scene.other] {
        running_command(&scene.db, one, "sed -i s/one/two/ src/a.txt", Utc::now()).await?;
    }
    let model = Model::with(Script::picking(scene.editor)).await;
    let decide = model.decide(&scene.db.persist)?;
    let running = watch(&scene, decide.clone());
    while !running
        .stats
        .ready
        .load(std::sync::atomic::Ordering::Acquire)
    {
        anyhow::ensure!(!running.handle.is_finished(), "the watcher ended");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    scene.repo.write("src/a.txt", "two")?;
    let marked = |all: &[ChangeEvent]| all.iter().any(|e| e.detail["author"] == "unanswered");
    wait_for(&scene.db, &scene.repo.root, "the mark", marked).await?;
    sqlx::query("UPDATE sessions.sessions SET cwd = '/work/elsewhere' WHERE id = $1")
        .bind(scene.editor)
        .execute(scene.db.persist.pool())
        .await?;
    Asker::new(scene.db.persist.clone(), decide)
        .pass(Utc::now() + Span::minutes(1))
        .await?;
    let all = events(&scene.db, &scene.repo.root).await?;
    assert_eq!(author(&all[0]), by(scene.editor));
    let kept = ["candidates", "folders", "naming"].map(|key| all[0].detail.get(key));
    assert_eq!(kept, [None, None, None]);
    let Scene { db, .. } = scene;
    stop(running, db).await
}

#[tokio::test]
async fn a_change_no_look_reached_counts_its_sessions_where_they_were_then() -> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(2).await? else {
        return Ok(());
    };
    for one in [scene.editor, scene.other] {
        command(&scene.db, one, "make fmt", scene.at).await?;
    }
    let naming = json!({
        "looked_back_ms": 2000,
        "seat": null,
        "machine": scene.db.persist.host_machine(),
        "folders": {scene.repo.root.clone(): [scene.editor, scene.other]},
    });
    sqlx::query("UPDATE sessions.sessions SET cwd = '/work/elsewhere' WHERE id = $1")
        .bind(scene.editor)
        .execute(scene.db.persist.pool())
        .await?;
    let detail = json!({"author": "pending", "naming": naming});
    let left = [scene.event(ChangeKind::ShellChange, "src/a.txt", detail)];
    let all = watched_until(&scene, &left, |all| {
        all.iter().all(|e| e.detail["author"] != "pending")
    })
    .await?;
    assert_eq!(author(&all[0]), unknown());
    let both = json!([scene.editor, scene.other]);
    assert_eq!(all[0].detail["candidates"], both);
    scene.finish().await
}
