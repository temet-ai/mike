use serde_json::{Value, json};

use super::file_report;
use crate::launch::fleet::leaves::check_output::exercised_output;
use crate::launch::fleet::leaves::report_judge_tests::{Fixture, commit_file, fixture};
use crate::launch::fleet::report::{REPORT_KIND, ReportRequest};
use crate::store::persistence::change_record::test_seed::{self, ToolUse};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch::NewLaunch;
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

async fn seated_in_a_terminal(f: &Fixture) -> anyhow::Result<()> {
    let mut launch = NewLaunch::new("none", &f.def.repo);
    launch.session_uuid = Some(f.seat);
    launch.run_id = Some(f.run.clone());
    launch.seat = Some("db-dev-P1".into());
    f.persist.launch().insert_launch(&launch).await?;
    Ok(())
}

async fn ran(f: &Fixture, command: &str, output: &str) -> anyhow::Result<()> {
    let pool = f.persist.pool();
    let project = f.persist.sentinel_project_id().await?;
    let session = f
        .persist
        .resolve_session_db_id(&f.seat.to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("the seat has no session row"))?;
    let at = test_seed::micros_now()?;
    let request = test_seed::request(pool, session, project, at).await?;
    test_seed::response(pool, request, at).await?;
    let bash = ToolUse {
        session_id: session,
        request_id: request,
        name: "Bash",
        file_path: None,
        at,
    };
    let id = test_seed::tool_use_with_input(pool, &bash, &json!({"command": command})).await?;
    test_seed::tool_result(pool, id, request, session, at).await?;
    sqlx::query("UPDATE tools.results SET content = $2 WHERE tool_use_id = $1")
        .bind(id)
        .bind(json!(output))
        .execute(pool)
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

const RAN: &str =
    "sed 's/\\x1b\\[[0-9;]*m//g' out_1.log \\\n  | grep -E '100%|ok'\nprintf 'done\\n'";

#[tokio::test]
async fn a_multi_line_command_that_was_run_is_found_as_it_was_written() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    seated_in_a_terminal(&f).await?;
    ran(&f, RAN, "100% of the cases\ndone").await?;
    ran(
        &f,
        &RAN.replace("out_1", "out-1").replace("100%", "100 of 100"),
        "of a command that only looks like it",
    )
    .await?;
    assert_eq!(
        exercised_output(&f.persist, &f.run, RAN).await,
        "100% of the cases\ndone"
    );
    let exercised = json!({"command": format!("\n{RAN}\n"), "exit": 0, "output_ref": "above"});
    let answer = reported(&f, exercised).await?;
    assert_eq!(answer["warnings"], json!([]), "{answer}");
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_report_is_told_which_command_mike_has_no_output_for() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    seated_in_a_terminal(&f).await?;
    commit_note(&f, "P1", &f.sha).await?;
    let other = f
        .receipt(&f.run, ("make other", None), (0, "not this one"))
        .await?;
    let cited = |id: i64| json!({"command": "make ghost", "exit": 0, "output_ref": format!("receipt {id}")});
    let answer = reported(&f, cited(other)).await?;
    assert_eq!(answer["status"], "waiting for the judge", "{answer}");
    assert_eq!(answer["refused"], json!([]), "{answer}");
    let warnings = answer["warnings"].as_array().cloned().unwrap_or_default();
    assert_eq!(warnings.len(), 1, "{answer}");
    let told = warnings[0].as_str().unwrap_or_default();
    assert!(
        told.starts_with("mike has no output for the exercised command `make ghost`: no seat"),
        "{told}"
    );

    let own = f
        .receipt(&f.run, ("make ghost", None), (0, "ghost: 3 passed"))
        .await?;
    let answer = reported(&f, cited(own)).await?;
    assert_eq!(
        answer["warnings"],
        json!([]),
        "the judge reads the receipt of the command: {answer}"
    );
    f.db.cleanup().await?;
    Ok(())
}
