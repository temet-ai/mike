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
use crate::llm::decisions::record::DecisionMode;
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

#[tokio::test]
async fn a_keep_the_model_had_no_answer_for_is_not_stored_and_is_judged_when_given_again()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let detail = json!({"author": "tool_call"});
    let (uuid, ids, _) = found(&f.handle, detail, "warning").await?;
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
