use serde_json::{Value, json};

use super::file_report;
use crate::launch::fleet::leaves::report_judge_tests::{Fixture, commit_file, fixture};
use crate::launch::fleet::report::{REPORT_KIND, ReportRequest};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::session_notes::{NewSessionNote, NoteOrder, SessionNoteFilter};

async fn commit_note(f: &Fixture, task: &str, sha: &str) -> anyhow::Result<()> {
    let tags = vec!["commit".to_string(), task.to_string()];
    let data = json!({"task": task, "sha": sha});
    f.persist
        .fleet()
        .create_session_note(
            f.seat,
            NewSessionNote {
                kind: Some("result"),
                title: "committed",
                body: None,
                status: None,
                tags: Some(&tags),
                data: Some(&data),
            },
        )
        .await?;
    Ok(())
}

async fn stored_report(f: &Fixture) -> anyhow::Result<Value> {
    let newest = SessionNoteFilter {
        kind: Some(REPORT_KIND),
        status: None,
        tag: None,
        q: None,
        order: NoteOrder::NewestFirst,
        limit: 1,
        offset: 0,
    };
    f.persist
        .launch()
        .fetch_session_notes(f.seat, newest)
        .await?
        .into_iter()
        .next()
        .map(|note| note.data)
        .ok_or_else(|| anyhow::anyhow!("the seat has no report note"))
}

async fn reported(f: &Fixture, exercised: Value) -> anyhow::Result<Value> {
    let request: ReportRequest = serde_json::from_value(json!({
        "session": f.seat, "task": "P1", "criteria": ["C1"], "exercised": exercised,
        "tests_changed": "none", "unestablished": []
    }))?;
    let fleet = f.fleet.to_string();
    let answer = file_report(&f.persist, (&f.def, &fleet, &f.run), request)
        .await
        .map_err(|err| anyhow::anyhow!("{err:?}"))?;
    Ok(serde_json::to_value(answer)?)
}

#[tokio::test]
async fn a_report_without_sha_and_commit_is_stored_with_the_tasks_newest_commit()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let exercised = json!({"command": "true", "exit": 0, "output_ref": "out.txt"});
    let none = reported(&f, exercised.clone()).await?;
    assert_eq!(none["commit"], Value::Null, "{none}");
    assert_eq!(
        none["status"], "recorded; without a commit no judge reads it",
        "{none}"
    );

    let first = commit_file(&f.def.repo, "mine/first.txt", "first of P1").await?;
    let newest = commit_file(&f.def.repo, "mine/second.txt", "second of P1").await?;
    let other = commit_file(&f.def.repo, "theirs/peer.txt", "work of P2").await?;
    for (task, sha) in [("P1", &first), ("P1", &newest), ("P2", &other)] {
        commit_note(&f, task, sha).await?;
    }
    let answer = reported(&f, exercised).await?;
    assert_eq!(answer["commit"], json!(newest), "{answer}");
    assert_eq!(answer["status"], "waiting for the judge", "{answer}");
    assert_eq!(stored_report(&f).await?["commit"], json!(newest));
    f.db.cleanup().await?;
    Ok(())
}
