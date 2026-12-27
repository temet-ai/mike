use std::time::Duration;

use chrono::{DateTime, Duration as Span, Utc};
use serde_json::json;

use super::model::{Model, Script};
use super::scene::{Scene, command, two_sessions};
use crate::change_record::ChangeKind;
use crate::change_record::placed::Placed;
use crate::change_record::watch::asker::{Asker, Pass};
use crate::change_record::watch::author_asked::{LATE_TEXT, learn_from_asked, start};
use crate::change_record::watch::author_evidence::{OTHERS_DID_NOT, SHELL_TEXT};
use crate::change_record::watch::author_history::{Recent, learn_from_recent};
use crate::change_record::watch::record::{Burst, Changed, Unnamed, Windows};
use crate::llm::decisions::trace;
use crate::store::persistence::change_record::test_seed::{
    ToolUse, request, response, tool_result, tool_use_with_input,
};
use crate::store::persistence::fleet_repo::FleetPersist as _;

const PATH: &str = "src/late.rs";
const TEXT: &str = "fn written_by_the_editor() {}\nfn and_nobody_else_wrote_this() {}\n";

async fn blob_of(scene: &Scene, text: &str) -> anyhow::Result<String> {
    scene.repo.write(PATH, text)?;
    let sha = scene.repo.git(&["hash-object", "-w", PATH]).await?;
    Ok(sha.trim().to_owned())
}

async fn asked_about(scene: &Scene, model: &Model) -> anyhow::Result<(i64, DateTime<Utc>)> {
    let after_sha = blob_of(scene, TEXT).await?;
    asked_about_step(scene, model, (None, after_sha)).await
}

async fn asked_about_step(
    scene: &Scene,
    model: &Model,
    (before_sha, after_sha): (Option<String>, String),
) -> anyhow::Result<(i64, DateTime<Utc>)> {
    let mut change = scene.event(ChangeKind::ShellChange, PATH, json!({"author": "pending"}));
    change.before_sha = before_sha.clone();
    change.after_sha = Some(after_sha.clone());
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[change])
        .await?;
    let burst = Burst {
        windows: Windows::of_files(scene.at, Span::seconds(2), Span::seconds(30)),
        placed: Placed::default(),
        changes: vec![Unnamed {
            id: ids[0],
            change: Changed::File {
                path: PATH.to_owned(),
                before_sha,
                after_sha: Some(after_sha),
            },
            owner: None,
        }],
    };
    let decide = model.decide(&scene.db.persist)?;
    let root = scene.repo.root.clone();
    scene.named_by_code(&root, burst, decide.clone()).await?;
    let now = Utc::now();
    let mut asker = Asker::new(scene.db.persist.clone(), decide);
    assert_eq!(asker.pass(now).await?, Pass::Through);
    trace::settled_within(&scene.db.persist, Duration::from_secs(10)).await;
    Ok((ids[0], now))
}

async fn written_by_the_editor(scene: &Scene, is_error: bool) -> anyhow::Result<i64> {
    let pool = scene.db.persist.pool();
    let sent = scene.at - Span::seconds(1);
    let request_id = request(pool, scene.editor, scene.db.project_id, sent).await?;
    response(pool, request_id, sent).await?;
    let absolute = scene.repo.git.absolute(PATH);
    let call = ToolUse {
        session_id: scene.editor,
        request_id,
        name: "Write",
        file_path: Some(&absolute.to_string_lossy()),
        at: sent,
    };
    let id = tool_use_with_input(pool, &call, &json!({"content": TEXT})).await?;
    let ended = scene.at + Span::seconds(1);
    tool_result(pool, id, request_id, scene.editor, ended).await?;
    if is_error {
        now_failed(scene, id, true).await?;
    }
    Ok(id)
}

async fn now_failed(scene: &Scene, tool_use: i64, is_error: bool) -> anyhow::Result<()> {
    sqlx::query("UPDATE tools.results SET is_error = $2 WHERE tool_use_id = $1")
        .bind(tool_use)
        .bind(is_error)
        .execute(scene.db.persist.pool())
        .await?;
    Ok(())
}

async fn labelled(scene: &Scene) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT item_key FROM decisions.learning_evidence
          WHERE point = 'change_author' AND source = $1 ORDER BY item_key",
    )
    .bind(LATE_TEXT)
    .fetch_all(scene.db.persist.pool())
    .await?)
}

async fn learnt(scene: &Scene, asked_at: DateTime<Utc>) -> anyhow::Result<()> {
    let persist = &scene.db.persist;
    let machine = persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("no host machine"))?;
    let later = asked_at + Span::minutes(40);
    let mut from = start(asked_at);
    while let Some(next) = learn_from_asked(persist, machine, from, later).await? {
        from = next;
    }
    Ok(())
}

async fn learnt_from_recent(
    scene: &Scene,
    recent: &mut Recent,
    now: DateTime<Utc>,
) -> anyhow::Result<()> {
    while !learn_from_recent(&scene.db.persist, recent, now).await? {}
    Ok(())
}

#[tokio::test]
async fn a_write_whose_row_came_after_the_answer_corrects_that_answer_on_the_same_item()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script::picking(scene.other)).await;
    let (change, asked_at) = asked_about(&scene, &model).await?;
    learnt(&scene, asked_at).await?;
    let beside = "SELECT e.source, e.target, e.incumbent, i.options ? e.target
                    FROM decisions.learning_evidence e
                    JOIN decisions.items i ON i.item_key = e.item_key AND i.axis = e.axis
                   WHERE e.point = 'change_author' AND e.item_key = $1";
    let key = format!("change:{change}");
    let pool = scene.db.persist.pool();
    let none: Vec<(String, String, Option<String>, bool)> =
        sqlx::query_as(beside).bind(&key).fetch_all(pool).await?;
    assert!(none.is_empty(), "an answer proves nothing by itself");

    written_by_the_editor(&scene, false).await?;
    learnt(&scene, asked_at).await?;
    learnt(&scene, asked_at).await?;
    let found: Vec<(String, String, Option<String>, bool)> =
        sqlx::query_as(beside).bind(&key).fetch_all(pool).await?;
    let (right, given) = (format!("s{}", scene.editor), format!("s{}", scene.other));
    assert_eq!(found, [(LATE_TEXT.to_owned(), right, Some(given), true)]);
    scene.finish().await
}

#[tokio::test]
async fn a_step_of_several_edits_in_one_reply_is_labelled_beside_the_answer_mike_gave()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let pool = scene.db.persist.pool();
    let sent = scene.at - Span::seconds(1);
    let request_id = request(pool, scene.editor, scene.db.project_id, sent).await?;
    response(pool, request_id, sent).await?;
    let absolute = scene.repo.git.absolute(PATH);
    for (old, new) in [("one", "ONE"), ("two", "TWO")] {
        let call = ToolUse {
            session_id: scene.editor,
            request_id,
            name: "Edit",
            file_path: Some(&absolute.to_string_lossy()),
            at: sent,
        };
        let input = json!({"old_string": old, "new_string": new});
        let id = tool_use_with_input(pool, &call, &input).await?;
        let ended = scene.at + Span::seconds(1);
        tool_result(pool, id, request_id, scene.editor, ended).await?;
    }
    let before = blob_of(&scene, "ONE\ntwo\n").await?;
    let after = blob_of(&scene, "ONE\nTWO\n").await?;
    let model = Model::with(Script::picking(scene.other)).await;
    let (change, asked_at) = asked_about_step(&scene, &model, (Some(before), after)).await?;
    assert_eq!(model.asked().await?.len(), 1, "code could not name it");
    learnt(&scene, asked_at).await?;
    let found: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT item_key, target, incumbent FROM decisions.learning_evidence
          WHERE point = 'change_author'",
    )
    .fetch_all(pool)
    .await?;
    let expected = (
        format!("change:{change}"),
        format!("s{}", scene.editor),
        Some(format!("s{}", scene.other)),
    );
    assert_eq!(found, [expected]);
    scene.finish().await
}

#[tokio::test]
async fn a_label_is_withdrawn_when_its_write_is_refuted_and_not_when_something_is_missing()
-> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script::picking(scene.other)).await;
    let (change, asked_at) = asked_about(&scene, &model).await?;
    let write = written_by_the_editor(&scene, false).await?;
    learnt(&scene, asked_at).await?;
    let pool = scene.db.persist.pool();
    sqlx::query(
        "INSERT INTO decisions.learning_examples
                (point, variant, axis, item_key, group_key, session_id, decided_at, available_at,
                 features, target, origins, writer, source, source_version, source_key, revision)
         SELECT point, variant, axis, 'change:0', group_key, session_id, decided_at, available_at,
                features, target, origins, writer, source, source_version, source_key, 1
           FROM decisions.learning_examples WHERE point = 'change_author'",
    )
    .execute(pool)
    .await?;
    let (untouched, read_again) = ("change:0".to_owned(), format!("change:{change}"));
    let both = [untouched.clone(), read_again];
    assert_eq!(labelled(&scene).await?, both);

    let file = scene.repo.git.absolute(PATH);
    let moved = "UPDATE tools.uses SET file_path = $2 WHERE id = $1";
    sqlx::query(moved)
        .bind(write)
        .bind("/elsewhere/late.rs")
        .execute(pool)
        .await?;
    learnt(&scene, asked_at).await?;
    assert_eq!(labelled(&scene).await?, both, "the write is out of sight");
    sqlx::query(moved)
        .bind(write)
        .bind(file.to_string_lossy())
        .execute(pool)
        .await?;

    now_failed(&scene, write, true).await?;
    learnt(&scene, asked_at).await?;
    assert_eq!(
        labelled(&scene).await?,
        [untouched],
        "only what was read again"
    );

    now_failed(&scene, write, false).await?;
    learnt(&scene, asked_at).await?;
    assert_eq!(
        labelled(&scene).await?,
        both,
        "a proof that holds counts again"
    );
    scene.finish().await
}

#[tokio::test]
async fn a_write_that_failed_proves_nothing_about_the_answer() -> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let model = Model::with(Script::picking(scene.other)).await;
    let (_, asked_at) = asked_about(&scene, &model).await?;
    written_by_the_editor(&scene, true).await?;
    learnt(&scene, asked_at).await?;
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.learning_examples WHERE point = 'change_author'",
    )
    .fetch_one(scene.db.persist.pool())
    .await?;
    assert_eq!(kept, 0);
    scene.finish().await
}

#[tokio::test]
async fn recent_changes_teach_who_wrote_them_and_who_did_not() -> anyhow::Result<()> {
    let Some(scene) = two_sessions(1).await? else {
        return Ok(());
    };
    let pool = scene.db.persist.pool();
    let write = format!("cat > {}/{PATH} <<'EOF'\n{TEXT}EOF", scene.repo.root);
    command(&scene.db, scene.editor, &write, scene.at).await?;
    let after_sha = blob_of(&scene, TEXT).await?;
    let mut by_command = scene.event(
        ChangeKind::ShellChange,
        PATH,
        json!({"author": "shell", "proven_by": "whole_text"}),
    );
    by_command.after_sha = Some(after_sha.clone());
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[by_command])
        .await?;
    let now = Utc::now();
    let mut recent = Recent::default();
    learnt_from_recent(&scene, &mut recent, now).await?;
    let found: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT source, item_key, target FROM decisions.learning_evidence
          WHERE point = 'change_author' ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let expected = (
        SHELL_TEXT.to_owned(),
        format!("change:{}", ids[0]),
        format!("s{}", scene.editor),
    );
    assert_eq!(found, [expected]);

    written_by_the_editor(&scene, false).await?;
    sqlx::query("DELETE FROM tools.uses WHERE input ->> 'command' = $1")
        .bind(&write)
        .execute(pool)
        .await?;
    let mut by_edit = scene.event(
        ChangeKind::Edit,
        PATH,
        json!({"author": "tool_call", "content_verified": true}),
    );
    by_edit.after_sha = Some(after_sha);
    let drawn = ids[0] + 8 - ids[0] % 8;
    sqlx::query(
        "SELECT setval(pg_get_serial_sequence('workspace.change_events', 'id'), $1, false)",
    )
    .bind(drawn)
    .execute(pool)
    .await?;
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[by_edit])
        .await?;
    assert_eq!(ids, [drawn]);
    learnt_from_recent(&scene, &mut recent, now).await?;
    let other: Vec<(String, String)> = sqlx::query_as(
        "SELECT item_key, target FROM decisions.learning_evidence
          WHERE point = 'change_author' AND source = $1",
    )
    .bind(OTHERS_DID_NOT)
    .fetch_all(pool)
    .await?;
    let expected = (
        format!("change:{drawn}/without_author"),
        "unknown".to_owned(),
    );
    assert_eq!(other, [expected]);
    scene.finish().await
}
