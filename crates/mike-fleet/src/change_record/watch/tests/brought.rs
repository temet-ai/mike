use chrono::{Duration as Span, Utc};
use serde_json::json;

use super::events;
use super::model::{Model, Script};
use super::scene::{Scene, command, running_command, two_idle_sessions};
use crate::change_record::ChangeKind;
use crate::change_record::placed::Placed;
use crate::change_record::watch::record::{Burst, Changed, Unnamed, Windows};
use crate::store::persistence::fleet_repo::FleetPersist as _;

const FILE: &str = "src/a.txt";
const SEEN_AFTER: i64 = 60;

async fn merged_side(scene: &Scene) -> anyhow::Result<String> {
    let repo = &scene.repo;
    repo.git(&["checkout", "-q", "-b", "side"]).await?;
    repo.write(FILE, "the version of the other branch")?;
    repo.git(&["commit", "-qam", "side"]).await?;
    repo.git(&["checkout", "-q", "main"]).await?;
    repo.git(&["merge", "-q", "--ff-only", "side"]).await?;
    repo.git(&["rev-parse", "HEAD:src/a.txt"]).await
}

async fn seen(scene: &Scene, after: &str) -> anyhow::Result<Vec<serde_json::Value>> {
    let model = Model::with(Script::picking(scene.editor)).await;
    let seen_at = Utc::now() + Span::seconds(SEEN_AFTER);
    for one in [scene.editor, scene.other] {
        let busy = format!("cd {} && cargo test {FILE}", scene.repo.root);
        running_command(&scene.db, one, &busy, seen_at).await?;
    }
    let mut event = scene.event(ChangeKind::ShellChange, FILE, json!({"author": "pending"}));
    event.after_sha = Some(after.to_owned());
    let ids = scene
        .db
        .persist
        .fleet()
        .insert_change_events(&[event])
        .await?;
    let burst = Burst {
        windows: Windows::of_files(seen_at, Span::seconds(2), Span::seconds(30)),
        placed: Placed::default(),
        changes: vec![Unnamed {
            id: ids[0],
            change: Changed::File {
                path: FILE.to_owned(),
                before_sha: None,
                after_sha: Some(after.to_owned()),
            },
            owner: None,
        }],
    };
    let decide = model.decide(&scene.db.persist)?;
    scene.named_by_code(&scene.repo.root, burst, decide).await?;
    model.asked().await
}

#[tokio::test]
async fn a_file_that_a_merge_brought_in_is_by_the_session_that_ran_the_merge() -> anyhow::Result<()>
{
    let Some(scene) = two_idle_sessions(0).await? else {
        return Ok(());
    };
    let merge = format!("cd {} && git merge -q --ff-only side", scene.repo.root);
    running_command(&scene.db, scene.other, &merge, Utc::now()).await?;
    let after = merged_side(&scene).await?;
    let asked = seen(&scene, &after).await?;
    let head = scene.repo.git(&["rev-parse", "HEAD"]).await?;
    let all = events(&scene.db, &scene.repo.root).await?;
    assert_eq!(all[0].session_id, Some(scene.other), "{all:?}");
    assert_eq!(all[0].detail["brought_by"], json!(head));
    assert!(asked.is_empty(), "{asked:?}");
    scene.finish().await
}

#[tokio::test]
async fn a_file_that_git_brought_in_for_no_session_has_no_author_and_no_question()
-> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(0).await? else {
        return Ok(());
    };
    let after = merged_side(&scene).await?;
    let asked = seen(&scene, &after).await?;
    let all = events(&scene.db, &scene.repo.root).await?;
    assert_eq!(all[0].session_id, None, "{all:?}");
    assert_eq!(all[0].detail["author"], "unknown");
    assert!(all[0].detail["brought_by"].is_string());
    assert!(asked.is_empty(), "{asked:?}");
    scene.finish().await
}

#[tokio::test]
async fn a_push_is_by_the_session_whose_output_reports_it_and_not_by_one_that_fetched()
-> anyhow::Result<()> {
    let Some(scene) = two_idle_sessions(0).await? else {
        return Ok(());
    };
    let fleet = scene.db.persist.fleet();
    let now = Utc::now();
    command(&scene.db, scene.other, "git push", now).await?;
    command(&scene.db, scene.editor, "git fetch && git push -n", now).await?;
    sqlx::query(
        "UPDATE tools.results r
            SET content = to_jsonb(said.output)
           FROM tools.uses u
           JOIN unnest($1::bigint[], $2::text[]) AS said(session_id, output)
             ON said.session_id = u.session_id
          WHERE r.tool_use_id = u.id",
    )
    .bind(vec![scene.other, scene.editor])
    .bind(vec![
        "   aaaaaaa..bbbbbbb12  main -> main",
        "   aaaaaaa..bbbbbbb12  main -> origin/main",
    ])
    .execute(scene.db.persist.pool())
    .await?;
    let (from, to) = (now - Span::seconds(5), now + Span::minutes(30));
    let tip = "bbbbbbb1234567";
    let found = fleet.pushes_that_reported(tip, from, to).await?;
    let sessions: Vec<i64> = found.iter().map(|push| push.session_id).collect();
    assert_eq!(sessions, [scene.other]);
    let unread = fleet.pushes_that_reported("no hash", from, to).await?;
    assert!(unread.is_empty());
    scene.finish().await
}
