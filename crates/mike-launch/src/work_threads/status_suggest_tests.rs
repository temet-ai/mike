use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};
use crate::store::persistence::work_threads::{
    CheckpointInput, HistoryEntry, MetaUpdate, StateFields,
};

fn answered(finished: f64, parked: f64) -> Asked {
    let noul = |p: f64| Answer::Noul {
        noul: p,
        confidence: None,
    };
    Asked::answered(BTreeMap::from([
        (FINISHED.to_owned(), noul(finished)),
        (PARKED.to_owned(), noul(parked)),
    ]))
}

fn reply(finished: f64, parked: f64) -> Value {
    json!({
        "model": "small-1",
        "answers": {
            FINISHED: {"type": "noul", "noul": finished},
            PARKED: {"type": "noul", "noul": parked}
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn stub(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn decider(server: &MockServer, persist: &PersistHandle) -> Decider {
    Decider::with_mode(
        persist,
        &typed_stub::overlay(&server.uri()),
        POINT,
        DecisionMode::On,
    )
}

async fn checkpointed(persist: &PersistHandle) -> anyhow::Result<i64> {
    checkpointed_with(persist, "").await
}

async fn checkpointed_with(persist: &PersistHandle, next_up: &str) -> anyhow::Result<i64> {
    let project = seed_project(persist.pool(), "/src/threads").await?;
    let files: Vec<String> = Vec::new();
    persist
        .launch()
        .checkpoint_work_thread(
            project,
            &CheckpointInput {
                slug: "frontend-motion",
                tldr: "All motion tokens shipped and verified.",
                state: StateFields {
                    where_we_are: "Everything shipped and verified on all machines.",
                    next_up,
                    blockers: "",
                    open_questions: "",
                    decisions: "",
                    files: &files,
                },
                session_uuid: None,
                commit_sha: None,
                contribution: None,
                meta: MetaUpdate {
                    title: Some("Frontend motion"),
                    status: Some("active"),
                    ..MetaUpdate::default()
                },
            },
        )
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(project)
}

async fn findings(persist: &PersistHandle, project: i64) -> anyhow::Result<usize> {
    let detail = persist
        .launch()
        .get_work_thread(project, "frontend-motion", HistoryPage::everything())
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(detail
        .history
        .iter()
        .filter(|e| e.kind == "finding")
        .count())
}

fn detail_at(next_up: &str, entry_body: Option<&str>, updated_at: DateTime<Utc>) -> ThreadDetail {
    ThreadDetail {
        thread: ThreadIdentity {
            id: 1,
            slug: "frontend-motion".to_owned(),
            title: None,
            goal: None,
            status: Some("active".to_owned()),
            branch: None,
            worktree: None,
            last_session_uuid: None,
            source_path: None,
            parse_error: None,
            created_at: updated_at,
            updated_at,
        },
        state: Some(ThreadState {
            tldr: "Shipped.".to_owned(),
            where_we_are: "Shipped.".to_owned(),
            next_up: next_up.to_owned(),
            blockers: String::new(),
            open_questions: String::new(),
            decisions: String::new(),
            files: Vec::new(),
            updated_at,
        }),
        acceptance_criteria: None,
        depends_on: Vec::new(),
        depended_on_by: Vec::new(),
        history: entry_body
            .map(|body| HistoryEntry {
                ord: 1,
                kind: "note".to_owned(),
                entry_date: updated_at.date_naive(),
                session_uuid: None,
                commit_sha: None,
                summary: String::new(),
                body: body.to_owned(),
                data: None,
                created_at: updated_at,
            })
            .into_iter()
            .collect(),
        history_total: 0,
        history_next_before_ord: None,
        sessions: Vec::new(),
    }
}

#[test]
fn a_thread_waiting_on_a_requested_deploy_is_held_back_for_two_days() {
    let now = Utc::now();
    let waiting = detail_at(
        "Waiting on the deploy I requested.",
        None,
        now - Duration::hours(5),
    );
    assert!(waits_on_outside_step(&waiting, now));
    let in_the_entry = detail_at(
        "",
        Some("Review requested, pending merge."),
        now - Duration::hours(5),
    );
    assert!(waits_on_outside_step(&in_the_entry, now));
    let stale = detail_at(
        "Waiting on the deploy I requested.",
        None,
        now - Duration::hours(49),
    );
    assert!(!waits_on_outside_step(&stale, now));
}

#[test]
fn a_finished_thread_that_only_mentions_a_deploy_is_not_held_back() {
    let now = Utc::now();
    let finished = detail_at(
        "",
        Some("Deployed to all machines and verified."),
        now - Duration::hours(2),
    );
    assert!(!waits_on_outside_step(&finished, now));
}

#[test]
fn facts_carry_the_hours_since_the_last_checkpoint() {
    let now = Utc::now();
    let detail = detail_at("", None, now - Duration::hours(7));
    let shown = detail
        .state
        .as_ref()
        .map(|latest| facts(&detail.thread, latest, now));
    let hours = shown.map(|shown| shown["hours_since_last_checkpoint"].clone());
    assert_eq!(hours, Some(json!(7)));
}

#[test]
fn compose_a_confident_finished_answer_suggests_done() {
    assert_eq!(
        compose(&answered(0.9, 0.1)),
        Some(Suggestion {
            status: "done",
            probability: 0.9
        })
    );
}

#[test]
fn effective_counts_the_rules_that_hold_a_suggestion_back() {
    let sure = answered(0.95, 0.1).answers;
    let finished = |next_up: &str| {
        let ask = json!({"state": {"next_up": next_up}});
        effective_finished(&sure, &ask)
    };
    assert_eq!(finished("").as_deref(), Some("true"));
    assert_eq!(finished("Merge it").as_deref(), Some("false"));
    let none = json!({"state": {}});
    assert_eq!(effective_parked(&sure, &none).as_deref(), Some("false"));
    assert_eq!(effective_parked(&BTreeMap::new(), &none), None);
}

#[test]
fn questions_about_a_thread_ask_for_parked_only_where_the_thread_says_so() {
    let asked = |tldr: &str| -> Vec<String> {
        questions_about(&json!({ "tldr": tldr }))
            .into_keys()
            .collect()
    };
    assert_eq!(asked("Everything shipped."), [FINISHED]);
    assert_eq!(asked("Parked until the audit."), [FINISHED, PARKED]);
}

#[test]
fn effective_reads_finished_alone_and_needs_both_where_both_were_asked() {
    let finished = answered(0.95, 0.1).answers;
    let alone: BTreeMap<String, Answer> = finished
        .iter()
        .filter(|(key, _)| *key == FINISHED)
        .map(|(key, answer)| (key.clone(), answer.clone()))
        .collect();
    let shipped = json!({"state": {"tldr": "Everything shipped."}});
    assert_eq!(
        effective_finished(&alone, &shipped).as_deref(),
        Some("true")
    );
    let parked = json!({"state": {"tldr": "Parked until the audit."}});
    assert_eq!(effective_finished(&alone, &parked), None);
    assert_eq!(
        effective_finished(&finished, &parked).as_deref(),
        Some("true")
    );
}

#[test]
fn compose_a_confident_parked_answer_suggests_parked() {
    assert_eq!(
        compose(&answered(0.2, 0.85)),
        Some(Suggestion {
            status: "parked",
            probability: 0.85
        })
    );
}

#[test]
fn compose_unsure_answers_and_failed_calls_suggest_nothing() {
    assert_eq!(compose(&answered(0.5, 0.4)), None);
    assert_eq!(compose(&Asked::failed_with("timeout")), None);
}

#[tokio::test]
async fn run_on_a_finished_looking_thread_writes_a_finding_and_leaves_the_status()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = checkpointed(&persist).await?;
    let server = stub(200, reply(0.95, 0.05)).await;
    let decider = decider(&server, &persist);
    run(&decider, &persist, project, "frontend-motion").await;
    assert_eq!(findings(&persist, project).await?, 1);
    run(&decider, &persist, project, "frontend-motion").await;
    assert_eq!(findings(&persist, project).await?, 1);
    let detail = persist
        .launch()
        .get_work_thread(project, "frontend-motion", HistoryPage::default())
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    assert_eq!(detail.thread.status.as_deref(), Some("active"));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn run_on_a_thread_with_a_step_left_writes_no_finding() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = checkpointed_with(&persist, "Measure it on the Mac.").await?;
    let server = stub(200, reply(0.95, 0.05)).await;
    let decider = decider(&server, &persist);
    run(&decider, &persist, project, "frontend-motion").await;
    assert_eq!(findings(&persist, project).await?, 0);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn run_with_a_failing_client_writes_nothing() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = checkpointed(&persist).await?;
    let server = stub(500, json!({})).await;
    let decider = decider(&server, &persist);
    run(&decider, &persist, project, "frontend-motion").await;
    assert_eq!(findings(&persist, project).await?, 0);
    persist.pool().close().await;
    db.cleanup().await
}

#[test]
fn shortened_names_each_field_that_is_too_long() {
    let long = "x".repeat(FIELD_CHARS + 1);
    let mut detail = detail_at(&long, None, Utc::now());
    detail.thread.goal = Some(long);
    let cut = detail
        .state
        .as_ref()
        .map(|state| shortened(&detail.thread, state));
    assert_eq!(
        cut.unwrap_or_default(),
        [
            "goal before its last 1200 characters",
            "next_up before its last 1200 characters"
        ]
    );
}
