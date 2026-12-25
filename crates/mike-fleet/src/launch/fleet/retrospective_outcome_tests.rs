use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support;
use crate::store::persistence::test_support::{seed_project, seed_two_sessions};
use crate::store::persistence::work_threads::{CheckpointInput, EntryInput, MetaUpdate};
use serde_json::json;
use uuid::Uuid;

use super::definition::FleetDefinition;
use super::retrospective::{Job, Phase, Retrospective, save};
use super::retrospective_outcome::{findings, mail, problem};
use super::retrospective_worker::cleanup;
use crate::store::persistence::fleet::NewFleet;
use crate::store::persistence::launch::NewRun;

#[test]
fn no_turns_is_a_failure_with_the_reason_even_when_nothing_else_is_known() {
    let reason = problem(0, 0, "fleet-runs", true).unwrap_or_default();
    assert!(reason.contains("no turns"), "{reason}");
    assert!(problem(0, 3, "fleet-runs", true).is_some());
}

#[test]
fn turns_without_a_finding_name_the_thread_that_stayed_empty() {
    let reason = problem(7, 0, "fleet-runs", true).unwrap_or_default();
    assert!(reason.contains("7 turns"), "{reason}");
    assert!(reason.contains("`fleet-runs`"), "{reason}");
    assert!(reason.contains("stopped before writing"), "{reason}");
    let missing = problem(7, 0, "fleet-runs", false).unwrap_or_default();
    assert!(missing.contains("does not exist"), "{missing}");
    assert_eq!(problem(7, 1, "fleet-runs", true), None);
}

#[test]
fn the_defaults_run_on_sonnet_and_write_to_the_fleet_runs_thread() {
    let defaults = Retrospective::default();
    assert_eq!(defaults.model, "sonnet");
    assert_eq!(defaults.thread, "fleet-runs");
    assert_eq!(defaults.issues_repo.as_deref(), Some("temet-ai/mike"));
    assert_eq!(defaults.questions.len(), 4);
    assert!(defaults.write.is_none());
    let parsed = FleetDefinition::from_value(&json!({"retrospective": {"enabled": true}}));
    assert_eq!(
        parsed.map(|def| def.retrospective),
        Ok(defaults),
        "a definition that omits the block gets the defaults"
    );
}

#[test]
fn the_definition_overrides_model_questions_and_where_it_writes() -> anyhow::Result<()> {
    let def = FleetDefinition::from_value(&json!({"retrospective": {
        "model": "opus", "questions": ["What slowed you down?"],
        "thread": "research-runs", "issues_repo": null,
    }}))
    .map_err(anyhow::Error::msg)?;
    assert_eq!(def.retrospective.model, "opus");
    assert_eq!(def.retrospective.questions, ["What slowed you down?"]);
    assert_eq!(def.retrospective.thread, "research-runs");
    assert_eq!(def.retrospective.issues_repo, None);
    let job = Job::new("run", &json!({}), json!([]));
    let args = super::retrospective_launch::args(&def, &job);
    assert!(args.windows(2).any(|pair| pair == ["--model", "opus"]));
    assert!(
        !args
            .last()
            .is_some_and(|settings| settings.contains("gh issue"))
    );
    Ok(())
}

#[test]
fn a_launch_without_user_settings_still_skips_the_bypass_permissions_dialog() -> anyhow::Result<()>
{
    let def = FleetDefinition::default();
    let job = Job::new("run", &json!({}), json!([]));
    let args = super::retrospective_launch::args(&def, &job);
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--setting-sources", "user"])
    );
    let settings: serde_json::Value =
        serde_json::from_str(args.last().ok_or_else(|| anyhow::anyhow!("no settings"))?)?;
    assert_eq!(settings["skipDangerousModePermissionPrompt"], true);
    Ok(())
}

#[test]
fn the_default_launch_can_debrief_and_write_but_not_edit_code() -> anyhow::Result<()> {
    let def = FleetDefinition::default();
    let job = Job::new("run", &json!({}), json!([]));
    let args = super::retrospective_launch::args(&def, &job);
    assert!(args.windows(2).any(|pair| pair == ["--model", "sonnet"]));
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--tools", "Read,Glob,Grep,Bash"])
    );
    let settings = args.last().ok_or_else(|| anyhow::anyhow!("no settings"))?;
    for allowed in [
        "Bash(claude -p --resume:*)",
        "Bash(gh issue create:*)",
        "mcp__mike__work_thread_add_entry",
        "mcp__mike__work_thread_checkpoint",
    ] {
        assert!(settings.contains(allowed), "{allowed} missing: {settings}");
    }
    for edit in ["\"Edit", "\"Write", "Bash(*", "Bash(git", "Bash(rm"] {
        assert!(!settings.contains(edit), "{edit} present: {settings}");
    }
    Ok(())
}

#[test]
fn the_prompt_carries_the_fixed_questions_the_thread_and_the_fork_command() -> anyhow::Result<()> {
    let def = FleetDefinition::default();
    let job = Job::new("run", &json!({}), json!([{"seat": "worker"}]));
    let row = fleet_row("prompted", None);
    let prompt = super::retrospective_launch::prompt(&row, &def, &job);
    assert!(
        prompt.contains(
            "`claude -p --resume <seat-session> --fork-session --tools \"\" -- \"<the questions>\"`"
        ),
        "--tools takes every word up to the next flag, so the questions follow `--`"
    );
    assert!(prompt.contains("effort between real work on your task and fleet machinery"));
    assert!(prompt.contains("system prompt of about ten lines"));
    assert!(prompt.contains("work thread `fleet-runs`"));
    assert!(prompt.contains("kind `finding`"));
    assert!(prompt.contains("gh issue create -R temet-ai/mike"));
    Ok(())
}

#[test]
fn the_prompt_gives_each_list_call_with_a_page_size_and_without_bodies_it_does_not_need()
-> anyhow::Result<()> {
    let row = fleet_row("prompted", None);
    let job = Job::new("run", &json!({}), json!([]));
    let prompt = super::retrospective_launch::prompt(&row, &FleetDefinition::default(), &job);
    for (tool, calls) in [
        ("list_fleet_results", 1),
        ("list_session_notes", 3),
        ("work_thread_list", 1),
    ] {
        let prefix = format!("{tool} {{");
        let given: Vec<serde_json::Value> = prompt
            .lines()
            .filter(|line| line.starts_with(&prefix))
            .map(|line| serde_json::from_str(&line[tool.len()..]))
            .collect::<Result<_, _>>()?;
        assert_eq!(given.len(), calls, "{tool}: {prompt}");
        for call in given {
            assert!(
                call["limit"].is_i64() && call["offset"] == 0,
                "{tool} {call}"
            );
            let select = call["select"].as_array().cloned().unwrap_or_default();
            assert!(!select.is_empty(), "{tool} {call}");
            assert!(
                call["kind"] == "finding"
                    || !select
                        .iter()
                        .any(|field| field.as_str().is_some_and(|f| f.ends_with("/body"))),
                "{tool} {call}"
            );
        }
    }
    Ok(())
}

fn fleet_row(slug: &str, created_by: Option<Uuid>) -> crate::store::persistence::fleet::FleetRow {
    crate::store::persistence::fleet::FleetRow {
        id: 1,
        fleet_uuid: Uuid::new_v4(),
        slug: slug.to_string(),
        display_path: "/repo".to_string(),
        project_id: None,
        location_uuid: None,
        state: "done".to_string(),
        definition: json!({}),
        missing: json!([]),
        run_id: None,
        start_report: None,
        created_by,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
        ready_at: None,
        started_at: None,
        finished_at: None,
    }
}

#[test]
fn the_author_mail_names_the_fleet_the_reason_and_the_thread() {
    let row = fleet_row("open-issues", Some(Uuid::new_v4()));
    let text = mail(&row, &FleetDefinition::default(), "no turns");
    assert!(
        text.starts_with("[mike] The retrospective of fleet open-issues ended failed: no turns.")
    );
    assert!(text.contains("`fleet-runs`"));
}

#[tokio::test]
async fn a_retrospective_with_no_turns_ends_failed_with_the_reason_and_tells_the_author()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; retrospective outcome DB test NOT RUN");
        return Ok(());
    };
    let persist = db.persist().await?;
    let repo = tempfile::tempdir()?;
    let repo_path = repo.path().to_string_lossy().to_string();
    let project = seed_project(persist.pool(), &repo_path).await?;
    let (author, silent) = (Uuid::new_v4(), Uuid::new_v4());
    seed_two_sessions(
        persist.pool(),
        &author.to_string(),
        &silent.to_string(),
        project,
    )
    .await?;
    crate::store::persistence::test_support::seed_fleet_folder(&persist, &repo_path).await?;
    let row = persist
        .fleet()
        .insert_fleet(&NewFleet {
            slug: format!("zero-turns-{}", Uuid::new_v4()),
            project_path: repo_path.clone(),
            definition: json!({"repo": repo_path}),
            missing: json!([]),
            created_by: Some(author),
        })
        .await?;
    let mut job = Job::new("source-run", &row.definition, json!([]));
    job.session = silent;
    job.run_id = format!("retro-{}", Uuid::new_v4());
    job.phase = Phase::Cleanup;
    persist
        .launch()
        .upsert_run(&NewRun {
            run_id: job.run_id.clone(),
            project_path: Some(repo_path.clone()),
            backend: "herdr".to_string(),
            workspace_ref: None,
            tab_ref: None,
        })
        .await?;
    let launch_id: i64 = sqlx::query_scalar(
        "INSERT INTO launch.launches (session_uuid, backend, folder, run_id, seat, pid)
         VALUES ($1, 'herdr', $2, $3, 'retrospective', 2000000000) RETURNING id",
    )
    .bind(silent)
    .bind(&repo_path)
    .bind(&job.run_id)
    .fetch_one(persist.pool())
    .await?;
    let row = save(&persist, &row, &job)
        .await?
        .ok_or_else(|| anyhow::anyhow!("job not saved"))?;
    cleanup(&persist, &row, job).await?;
    let (closed, reason, exited): (bool, Option<String>, Option<bool>) = sqlx::query_as(
        "SELECT closed_at IS NOT NULL, close_reason, close_process_exited FROM launch.launches WHERE id = $1",
    )
    .bind(launch_id)
    .fetch_one(persist.pool())
    .await?;
    assert!(closed, "the retrospective launch is still open");
    assert_eq!(
        reason.as_deref(),
        Some(super::retrospective_worker::CLOSE_REASON)
    );
    assert_eq!(exited, Some(true));
    let after = persist
        .fleet()
        .find_fleet(&row.fleet_uuid.to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("fleet missing"))?;
    let recorded: Job = serde_json::from_value(after.definition["retrospective_job"].clone())?;
    assert_eq!(recorded.phase, Phase::Failed);
    let reason = recorded.problem.unwrap_or_default();
    assert!(reason.contains("no turns"), "{reason}");
    let told: Vec<String> = sqlx::query_scalar(
        "SELECT m.body FROM mailbox.messages m JOIN sessions.sessions s ON s.id = m.to_session_id WHERE s.session_uuid = $1",
    )
    .bind(author)
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("ended failed"), "{}", told[0]);
    assert!(told[0].contains("no turns"), "{}", told[0]);
    db.cleanup().await
}

#[tokio::test]
async fn only_finding_entries_by_the_retrospective_session_count() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; retrospective findings DB test NOT RUN");
        return Ok(());
    };
    let persist = db.persist().await?;
    let path = format!("/tmp/findings-{}", Uuid::new_v4());
    let project = seed_project(persist.pool(), &path).await?;
    let (retro, other) = (Uuid::new_v4(), Uuid::new_v4());
    seed_two_sessions(
        persist.pool(),
        &retro.to_string(),
        &other.to_string(),
        project,
    )
    .await?;
    let row = fleet_row("findings", None);
    let row = crate::store::persistence::fleet::FleetRow {
        display_path: path.clone(),
        project_id: Some(project),
        location_uuid: None,
        ..row
    };
    let def = FleetDefinition::default();
    assert_eq!(findings(&persist, &row, &def, retro).await?, 0);
    persist
        .launch()
        .checkpoint_work_thread(
            project,
            &CheckpointInput {
                slug: "fleet-runs",
                tldr: "fleet runs",
                state: Default::default(),
                session_uuid: Some(retro),
                commit_sha: None,
                contribution: None,
                meta: MetaUpdate {
                    title: Some("Fleet runs"),
                    ..Default::default()
                },
            },
        )
        .await?;
    assert_eq!(findings(&persist, &row, &def, retro).await?, 0);
    for (session, kind) in [(other, "finding"), (retro, "note"), (retro, "finding")] {
        persist
            .launch()
            .add_work_thread_entry(
                project,
                &EntryInput {
                    slug: "fleet-runs",
                    kind,
                    body: "body",
                    summary: Some("summary"),
                    session_uuid: Some(session),
                    commit_sha: None,
                    data: None,
                },
            )
            .await?;
    }
    assert_eq!(findings(&persist, &row, &def, retro).await?, 1);
    db.cleanup().await
}

#[tokio::test]
async fn the_launch_creates_a_missing_thread_and_the_outcome_can_tell_it_was_missing()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; retrospective thread DB test NOT RUN");
        return Ok(());
    };
    let persist = db.persist().await?;
    let path = format!("/tmp/thread-{}", Uuid::new_v4());
    let project = seed_project(persist.pool(), &path).await?;
    let row = crate::store::persistence::fleet::FleetRow {
        display_path: path,
        project_id: Some(project),
        location_uuid: None,
        ..fleet_row("thread", None)
    };
    let def = FleetDefinition::default();
    assert!(!super::retrospective_outcome::thread_exists(&persist, &row, &def).await?);
    super::retrospective_launch::ensure_thread(&persist, &row, &def).await?;
    assert!(super::retrospective_outcome::thread_exists(&persist, &row, &def).await?);
    super::retrospective_launch::ensure_thread(&persist, &row, &def).await?;
    Ok(())
}
