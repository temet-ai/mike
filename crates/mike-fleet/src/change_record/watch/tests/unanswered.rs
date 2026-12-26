use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{Duration as Span, Utc};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::model::{Model, Script};
use super::scene::{Scene, by, command, running_command, two_idle_sessions, two_sessions, waiting};
use super::{events, quick, stop, wait_for, with_path};
use crate::change_record::ChangeEvent;
use crate::change_record::watch::asker::{Asker, Pass};
use crate::change_record::watch::{Checkout, start_with};
use crate::store::persistence::change_record::test_seed::{
    ToolUse, request, response, session, tool_use_with_input,
};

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

#[tokio::test]
async fn a_question_that_runs_out_of_time_counts_for_itself_and_holds_up_no_other()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script {
        slow: Some("src/b.txt"),
        ..Script::picking(scene.editor)
    })
    .await;
    let decide = model.decide_within(&scene.db.persist, std::time::Duration::from_millis(300))?;
    scene
        .files_changed(&["src/a.txt", "src/b.txt"], decide.clone())
        .await?;
    let newer = Scene {
        at: scene.at + Span::seconds(1),
        ..scene
    };
    newer.files_changed(&["src/c.txt"], decide.clone()).await?;
    let mut asker = Asker::new(newer.db.persist.clone(), decide);
    assert_eq!(asker.pass(Utc::now()).await?, Pass::Through);
    let named = by(newer.editor);
    assert_eq!(newer.authors().await?, [named.clone(), waiting(), named]);
    let tries: Vec<i32> = sqlx::query_scalar(
        "SELECT tries FROM workspace.change_author_questions ORDER BY change_event_id",
    )
    .fetch_all(newer.db.persist.pool())
    .await?;
    assert_eq!(tries, [0, 1, 0]);
    newer.finish().await
}
