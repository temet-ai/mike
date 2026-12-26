use anyhow::Context;
use serde_json::json;
use uuid::Uuid;

use super::code_scan::{finding, scan_of};
use super::fixture;
use super::seed::{CHECKOUT, event, project, session};
use crate::change_record::ChangeKind;
use crate::change_record::code_scan::answer::{Claim, answer};
use crate::change_record::code_scan::judge;
use crate::launch::fleet::decisions::test_support::{jev_decider, noul_body, stub_jev};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::trace;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use mike_base::code_notes::Delivered;

async fn found(
    handle: &PersistHandle,
    detail: serde_json::Value,
    severity: &str,
) -> anyhow::Result<(Uuid, Vec<i64>, i64)> {
    let pool = handle.pool();
    let project_id = project(pool).await?;
    let author = session(pool, project_id, None).await?;
    let uuid: Uuid = sqlx::query_scalar("SELECT session_uuid FROM sessions.sessions WHERE id = $1")
        .bind(author)
        .fetch_one(pool)
        .await?;
    let mut edit = event(project_id, ChangeKind::Edit, &["src/a.rs"]);
    edit.session_id = Some(author);
    edit.detail = detail;
    let ids = handle.fleet().insert_change_events(&[edit]).await?;
    let mut added = vec![finding("r", "fp-a"), finding("r", "fp-b")];
    for f in &mut added {
        f.severity = severity.to_owned();
    }
    handle
        .fleet()
        .record_code_scan(&scan_of(ids[0], &["fp-a", "fp-b"], added))
        .await?;
    let rows: Vec<i64> = sqlx::query_scalar("SELECT id FROM workspace.code_findings ORDER BY id")
        .fetch_all(pool)
        .await?;
    Ok((uuid, rows, project_id))
}

async fn outcomes(handle: &PersistHandle) -> anyhow::Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT outcome FROM workspace.code_findings ORDER BY id")
            .fetch_all(handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn one_number_covers_the_group_and_proof_refuses_not_mine() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let (uuid, ids, _) = found(
        &f.handle,
        json!({"author": "tool_call", "tool_name": "Edit"}),
        "warning",
    )
    .await?;
    let ruling = answer(&f.handle, None, ids[1], uuid, Claim::NotMine, "").await?;
    assert_eq!((ruling.answer, ruling.findings), ("refused", 2));
    assert_eq!(outcomes(&f.handle).await?, ["open", "open"]);

    let other = answer(&f.handle, None, ids[0], Uuid::new_v4(), Claim::NotMine, "").await?;
    assert_eq!(
        other.answer, "gone",
        "a session answers only its own findings"
    );
    f.handle
        .fleet()
        .record_code_answer(&ids, "kept", "why", "Accepted")
        .await?;
    assert_eq!(outcomes(&f.handle).await?, ["kept", "kept"]);
    assert_eq!(f.handle.fleet().code_keeps_today(uuid, "r").await?, 1);
    Ok(())
}

#[tokio::test]
async fn an_inferred_shell_change_can_be_disowned() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "shell", "inferred": true});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
    let ruling = answer(&f.handle, None, ids[0], uuid, Claim::NotMine, "").await?;
    assert_eq!(ruling.answer, "not_mine");
    assert_eq!(outcomes(&f.handle).await?, ["not_mine", "not_mine"]);
    Ok(())
}

#[tokio::test]
async fn an_error_waits_for_the_operator_and_stays_open_until_accepted() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "error").await?;
    let reason = "The value is a constant in this file.";
    let ruling = answer(&f.handle, None, ids[0], uuid, Claim::Keep, reason).await?;
    assert_eq!(ruling.answer, "waiting");
    sqlx::query("UPDATE workspace.code_findings SET delivered_at = now() - interval '2 hours'")
        .execute(f.handle.pool())
        .await?;
    f.handle.fleet().settle_code_findings().await?;
    assert_eq!(outcomes(&f.handle).await?, ["open", "open"]);
    let listed = f.handle.fleet().code_findings_for_operator().await?;
    let row = listed.first().context("nothing waits for the operator")?;
    assert_eq!((listed.len(), row.lines.len()), (1, 2));
    let accepted = f.handle.fleet().accept_waiting_code_answer(row.id).await?;
    assert_eq!(accepted.len(), 2);
    assert_eq!(outcomes(&f.handle).await?, ["kept", "kept"]);
    Ok(())
}

#[tokio::test]
async fn a_committed_unanswered_finding_is_reminded_once() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, project_id) = found(&f.handle, detail, "warning").await?;
    f.handle
        .fleet()
        .mark_code_findings_delivered(&[Delivered {
            finding_id: ids[0],
            request_id: Some(1),
            via: mike_base::code_notes::VIA_REQUEST,
        }])
        .await?;
    let mut commit = event(project_id, ChangeKind::Commit, &["src/a.rs"]);
    commit.at = chrono::Utc::now() + chrono::Duration::seconds(5);
    f.handle.fleet().insert_change_events(&[commit]).await?;
    f.handle.fleet().settle_code_findings().await?;
    let roots = vec![CHECKOUT.to_owned()];
    let due = f.handle.fleet().code_findings_to_remind(&roots).await?;
    assert_eq!(
        due.iter().map(|d| (d.id, d.session)).collect::<Vec<_>>(),
        [(ids[0], uuid)]
    );
    let again = f.handle.fleet().code_findings_to_remind(&roots).await?;
    assert!(again.is_empty());
    Ok(())
}

async fn stored_answers(handle: &PersistHandle) -> anyhow::Result<Vec<Option<String>>> {
    Ok(
        sqlx::query_scalar("SELECT answer FROM workspace.code_findings ORDER BY id")
            .fetch_all(handle.pool())
            .await?,
    )
}

const FACT: &str = "The value is a constant in this file.";
const OTHER: &str = "The rule is about loops and this is not one.";
const FLAGGED: &str = "fn a() {\n    one();\n    let x = 1;\n}\n";
const REWRITTEN: &str = "fn a() {\n    one();\n}\n";

async fn on_disk(handle: &PersistHandle, code: &str) -> anyhow::Result<tempfile::TempDir> {
    let checkout = tempfile::tempdir()?;
    std::fs::create_dir(checkout.path().join("src"))?;
    std::fs::write(checkout.path().join("src/a.rs"), code)?;
    sqlx::query("UPDATE workspace.code_findings SET checkout = $1")
        .bind(checkout.path().to_string_lossy().into_owned())
        .execute(handle.pool())
        .await?;
    Ok(checkout)
}

async fn accepting() -> wiremock::MockServer {
    stub_jev(200, noul_body(&[("specific", 0.9), ("defers", 0.1)])).await
}

async fn times_asked(server: &wiremock::MockServer) -> usize {
    server.received_requests().await.map_or(0, |all| all.len())
}

async fn why_not_asked(decider: &Decider) -> anyhow::Result<Vec<(String, String)>> {
    trace::settled(decider.persist()).await;
    Ok(sqlx::query_as(
        "SELECT eligibility, reason FROM decisions.opportunities WHERE point = $1 ORDER BY reason",
    )
    .bind(judge::POINT)
    .fetch_all(decider.persist().pool())
    .await?)
}

#[tokio::test]
async fn a_keep_the_model_had_no_answer_for_is_not_stored_and_is_judged_when_given_again()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
    let _checkout = on_disk(&f.handle, FLAGGED).await?;
    let silent = stub_jev(500, json!({})).await;
    let decider = jev_decider(&silent, &f.handle, judge::POINT, DecisionMode::On);
    let ruling = answer(&f.handle, Some(&decider), ids[0], uuid, Claim::Keep, FACT).await?;
    assert_eq!(ruling.answer, "unanswered");
    assert!(ruling.message.contains("again"), "{}", ruling.message);
    assert!(ruling.ids.is_empty(), "the note to the session stays");
    assert_eq!(stored_answers(&f.handle).await?, [None, None]);
    assert_eq!(outcomes(&f.handle).await?, ["open", "open"]);
    let for_operator = f.handle.fleet().code_findings_for_operator().await?;
    assert!(for_operator.is_empty());

    let answers = noul_body(&[("specific", 0.9), ("defers", 0.1)]);
    let answering = stub_jev(200, answers).await;
    let decider = jev_decider(&answering, &f.handle, judge::POINT, DecisionMode::On);
    let ruling = answer(&f.handle, Some(&decider), ids[0], uuid, Claim::Keep, FACT).await?;
    assert_eq!(ruling.answer, "kept");
    assert_eq!(outcomes(&f.handle).await?, ["kept", "kept"]);
    Ok(())
}

#[tokio::test]
async fn a_keep_waits_for_the_operator_while_the_point_is_off() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
    let ruling = answer(&f.handle, None, ids[0], uuid, Claim::Keep, FACT).await?;
    assert_eq!(ruling.answer, "waiting");
    let waiting = Some("waiting".to_owned());
    assert_eq!(stored_answers(&f.handle).await?, [waiting.clone(), waiting]);
    Ok(())
}

#[tokio::test]
async fn a_keep_the_model_gives_no_usable_answer_to_goes_to_the_operator_at_the_third_try()
-> anyhow::Result<()> {
    let mut declined = noul_body(&[("defers", 0.1)]);
    declined["answers"]["specific"] = json!({"type": "refusal"});
    goes_to_the_operator_at_the_third_try(200, declined).await
}

#[tokio::test]
async fn a_keep_the_server_rejects_goes_to_the_operator_at_the_third_try() -> anyhow::Result<()> {
    goes_to_the_operator_at_the_third_try(413, json!({})).await
}

async fn goes_to_the_operator_at_the_third_try(
    status: u16,
    body: serde_json::Value,
) -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
    let _checkout = on_disk(&f.handle, FLAGGED).await?;
    let server = stub_jev(status, body).await;
    let decider = jev_decider(&server, &f.handle, judge::POINT, DecisionMode::On);
    let mut given = Vec::new();
    for _ in 0..3 {
        let ruling = answer(&f.handle, Some(&decider), ids[0], uuid, Claim::Keep, FACT).await?;
        given.push(ruling.answer);
    }
    assert_eq!(given, ["refused", "refused", "waiting"]);
    Ok(())
}

#[tokio::test]
async fn a_keep_without_the_flagged_code_stores_nothing_or_goes_to_the_operator_and_no_model_is_asked()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
    let checkout = on_disk(&f.handle, REWRITTEN).await?;
    let server = accepting().await;
    let decider = jev_decider(&server, &f.handle, judge::POINT, DecisionMode::On);
    let ruling = answer(&f.handle, Some(&decider), ids[0], uuid, Claim::Keep, FACT).await?;
    assert_eq!(ruling.answer, "unanswered");
    assert!(ruling.message.contains("no longer"), "{}", ruling.message);
    assert_eq!(stored_answers(&f.handle).await?, [None, None]);

    std::fs::remove_file(checkout.path().join("src/a.rs"))?;
    let ruling = answer(&f.handle, Some(&decider), ids[0], uuid, Claim::Keep, OTHER).await?;
    assert_eq!(ruling.answer, "waiting");
    let waiting = Some("waiting".to_owned());
    assert_eq!(stored_answers(&f.handle).await?, [waiting.clone(), waiting]);
    assert_eq!(outcomes(&f.handle).await?, ["open", "open"]);

    assert_eq!(times_asked(&server).await, 0);
    let missing = |why: &str| ("evidence_missing".to_owned(), why.to_owned());
    assert_eq!(
        why_not_asked(&decider).await?,
        [
            missing("file_not_readable"),
            missing("flagged_code_is_gone")
        ]
    );
    Ok(())
}

#[tokio::test]
async fn each_reason_for_a_finding_is_a_case_and_the_same_reason_again_is_not() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
    let _checkout = on_disk(&f.handle, FLAGGED).await?;
    let server = accepting().await;
    let decider = jev_decider(&server, &f.handle, judge::POINT, DecisionMode::On);
    let group = f.handle.fleet().code_answer_group(ids[0], uuid).await?;
    for reason in [FACT, OTHER, FACT] {
        let judged = judge::judge(&decider, &group, reason).await;
        assert_eq!(judged, judge::Judged::Accepted);
    }
    trace::settled(decider.persist()).await;
    let cases: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.item_key, count(DISTINCT i.question_key)
           FROM decisions.items i
           JOIN decisions.opportunities o ON o.id = i.opportunity_id
          WHERE o.point = $1 AND o.subject_key = $2
          GROUP BY i.item_key",
    )
    .bind(judge::POINT)
    .bind(format!("finding:{}", ids[0]))
    .fetch_all(f.handle.pool())
    .await?;
    let named = format!("finding:{}/", ids[0]);
    assert_eq!(cases.len(), 2, "{cases:?}");
    let places: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT destination FROM decisions.effects WHERE consumer = 'code_finding' ORDER BY 1",
    )
    .fetch_all(f.handle.pool())
    .await?;
    let mut named_cases: Vec<&String> = cases.iter().map(|(case, _)| case).collect();
    named_cases.sort();
    assert_eq!(places.iter().collect::<Vec<_>>(), named_cases);
    for (case, questions) in &cases {
        assert!(case.starts_with(&named), "{case}");
        assert_eq!(*questions, 2);
    }
    Ok(())
}
