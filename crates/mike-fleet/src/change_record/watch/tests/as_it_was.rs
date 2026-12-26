use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{DateTime, Duration as Span, Utc};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::model::{Model, Script};
use super::scene::{Scene, author, by, command, running_command, two_idle_sessions, two_sessions};
use super::{events, quick, stop, wait_for};
use crate::change_record::placed::Placed;
use crate::change_record::watch::asker::Asker;
use crate::change_record::watch::naming::Namer;
use crate::change_record::watch::record::{Burst, Changed, Moment, Unnamed, Windows};
use crate::change_record::watch::{Checkout, Decide, Running, WatchConfig, WatchStats, start_with};
use crate::change_record::{ChangeEvent, ChangeKind, ChangeQuery, NewChangeEvent};
use crate::launch::fleet::decisions::test_support::DecisionsFixture;
use crate::store::persistence::change_record::author_questions::NewAuthorQuestion;
use crate::store::persistence::change_record::test_seed::{
    ToolUse, request, response, tool_use_with_input,
};
use crate::store::persistence::fleet_repo::FleetPersist as _;

fn nobody() -> Decide {
    Arc::new(|| None)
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
    while !running.stats.ready.load(Ordering::Acquire) {
        anyhow::ensure!(!running.handle.is_finished(), "the watcher ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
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

const SEATED: &str = "/tmp/decisions-test";
const OWNED: &str = "src/parser/a.rs";

async fn both_seats_run_a_command(
    fx: &DecisionsFixture,
    at: DateTime<Utc>,
) -> anyhow::Result<(i64, i64)> {
    let pool = fx.handle.pool();
    let placed: Vec<(i64, i64)> = sqlx::query_as(
        "WITH placed AS (
             UPDATE sessions.sessions SET cwd = $3 WHERE session_uuid IN ($1, $2)
             RETURNING id, project_id, session_uuid)
         SELECT id, project_id FROM placed ORDER BY session_uuid = $1 DESC",
    )
    .bind(fx.worker)
    .bind(fx.peer)
    .bind(SEATED)
    .fetch_all(pool)
    .await?;
    let [owner, _] = placed[..] else {
        anyhow::bail!("two seats expected, not {placed:?}");
    };
    for (session_id, project) in placed {
        let request_id = request(pool, session_id, project, at).await?;
        response(pool, request_id, at).await?;
        let bash = ToolUse {
            session_id,
            request_id,
            name: "Bash",
            file_path: None,
            at,
        };
        tool_use_with_input(pool, &bash, &json!({"command": "make fmt"})).await?;
    }
    Ok(owner)
}

async fn owned_file_changed(
    fx: &DecisionsFixture,
    project_id: i64,
    at: DateTime<Utc>,
) -> anyhow::Result<Burst> {
    let moment = Moment {
        windows: Windows::of_files(at, Span::seconds(2), Span::seconds(30)),
        placed: Placed::default(),
        machine: fx.handle.host_machine(),
    };
    let event = NewChangeEvent {
        project_id,
        checkout: SEATED.to_owned(),
        at,
        kind: ChangeKind::ShellChange,
        session_id: None,
        run_id: None,
        task: None,
        paths: vec![OWNED.to_owned()],
        subject: format!("modified {OWNED}"),
        detail: json!({"author": "pending", "naming": moment.naming()}),
        before_sha: None,
        after_sha: None,
    };
    let ids = fx.handle.fleet().insert_change_events(&[event]).await?;
    Ok(moment.burst(vec![Unnamed {
        id: ids[0],
        change: Changed::File {
            path: OWNED.to_owned(),
            before_sha: None,
            after_sha: None,
        },
        marked: None,
        owner: None,
    }]))
}

async fn one_look(fx: &DecisionsFixture, burst: Option<Burst>) -> anyhow::Result<ChangeEvent> {
    let stats = Arc::new(WatchStats::default());
    let (send, bursts) = mpsc::unbounded_channel();
    let delay = Duration::from_millis(100);
    let handle = fx.handle.clone();
    let mut namer = Namer::new(handle, SEATED, nobody(), stats.clone(), delay, bursts);
    match burst {
        Some(burst) => send.send(burst)?,
        None => namer.take_up_unfinished(Duration::from_secs(30)).await,
    }
    let stopped = CancellationToken::new();
    let naming = tokio::spawn(namer.run(stopped.clone()));
    while stats.authors_named.load(Ordering::Acquire) == 0 {
        anyhow::ensure!(!naming.is_finished(), "the naming task ended");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    stopped.cancel();
    naming.await?;
    let query = ChangeQuery::everything_after(SEATED, 0, 10);
    let mut all = fx.handle.fleet().change_events_after(&query).await?;
    anyhow::ensure!(all.len() == 1, "one change expected: {all:?}");
    Ok(all.remove(0))
}

#[tokio::test]
async fn the_seat_that_owned_the_file_at_the_first_look_stays_its_author_after_a_restart()
-> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let at = Utc::now() - Span::minutes(5);
    let (owner, project_id) = both_seats_run_a_command(&fx, at).await?;
    let burst = owned_file_changed(&fx, project_id, at).await?;
    let first = one_look(&fx, Some(burst)).await?;
    assert_eq!(first.session_id, Some(owner));
    assert_eq!(first.detail["naming"]["owner"], owner);
    let restarted = one_look(&fx, None).await?;
    assert_eq!(restarted.session_id, Some(owner));
    fx.finish().await
}

#[tokio::test]
async fn a_session_counted_at_the_first_look_still_counts_when_the_record_had_missed_it()
-> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(1).await? else {
        return Ok(());
    };
    for one in [scene.editor, scene.other] {
        command(&scene.db, one, "sed -i s/one/two/ src/a.txt", scene.at).await?;
    }
    let pending = json!({"author": "pending"});
    let left = [scene.event(ChangeKind::ShellChange, "src/a.txt", pending)];
    let ids = scene.db.persist.fleet().insert_change_events(&left).await?;
    let burst = Burst {
        windows: Windows::of_files(scene.at, Span::seconds(2), Span::seconds(30)),
        placed: Placed {
            then: Some(Arc::new(vec![(scene.editor, scene.repo.root.clone())])),
            late: false,
        },
        changes: vec![Unnamed {
            id: ids[0],
            change: Changed::File {
                path: "src/a.txt".to_owned(),
                before_sha: None,
                after_sha: None,
            },
            marked: None,
            owner: None,
        }],
    };
    let model = Model::with(Script::picking(scene.other)).await;
    let decide = model.decide(&scene.db.persist)?;
    let root = scene.repo.root.clone();
    scene.named_by_code(&root, burst, decide.clone()).await?;
    Asker::new(scene.db.persist.clone(), decide)
        .pass(Utc::now())
        .await?;
    assert_eq!(scene.authors().await?, [by(scene.other)]);
    scene.finish().await
}

#[tokio::test]
async fn changes_that_still_wait_end_as_unknown_when_their_checkout_is_removed()
-> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(0).await? else {
        return Ok(());
    };
    let pending = json!({"author": "pending", "naming": {"looked_back_ms": 2000}});
    let left = [scene.event(ChangeKind::ShellChange, "src/a.txt", pending)];
    scene.db.persist.fleet().insert_change_events(&left).await?;
    let checkout = Checkout {
        root: scene.repo.root.clone(),
        project_id: scene.db.project_id,
    };
    let config = WatchConfig {
        author_delay: Duration::from_secs(3600),
        ..quick(false)
    };
    let persist = scene.db.persist.clone();
    let running = start_with(
        persist,
        checkout,
        config,
        nobody(),
        CancellationToken::new(),
    );
    while !running.stats.ready.load(Ordering::Acquire) {
        anyhow::ensure!(!running.handle.is_finished(), "the watcher ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    std::fs::remove_dir_all(&scene.repo.root)?;
    running.handle.await?;
    let all = events(&scene.db, &scene.repo.root).await?;
    assert_eq!(author(&all[0]), unknown());
    assert!(all.iter().all(|e| e.detail.get("naming").is_none()));
    scene.finish().await
}
