use serde_json::Value;

use super::judge_jev::POINT;
use super::report_judge::judge_report_with;
use super::report_judge_tests::fixture;
use super::tests::Canned;
use crate::launch::fleet::decisions::test_support::{jev_decider, noul_body, stub_jev};
use crate::launch::fleet::floor::Outcome;
use crate::llm::decisions::record::DecisionMode;
use crate::store::persistence::fleet_repo::FleetPersist as _;

type HandedOn = (String, Option<String>, Option<String>);

#[tokio::test]
async fn a_fail_of_the_small_model_alone_goes_to_the_model_judge_whose_verdict_is_recorded()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let unmet = noul_body(&[("criterion_1", 0.05), ("runs_check_1", 0.05)]);
    let server = stub_jev(200, unmet).await;
    let decider = jev_decider(&server, &f.persist, POINT, DecisionMode::On);
    let judged_by = async |model: &Canned| {
        let floor = Outcome::Passed { sha: f.sha.clone() };
        judge_report_with(
            Some(&decider),
            model,
            &f.persist,
            &f.def,
            (&f.report(), floor),
        )
        .await
    };
    let silent = Canned::new(Vec::new());
    assert!(judged_by(&silent).await.is_err());
    assert_eq!(silent.calls(), 1);
    assert!(f.verdicts().await?.is_empty());
    assert!(f.inbox().await?.is_empty());

    judged_by(&Canned::new(vec![f.answer("pass", Value::Null)])).await?;
    let verdicts = f.verdicts().await?;
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    assert_eq!(verdicts[0].payload["passed"], true);
    assert!(f.inbox().await?.is_empty());

    crate::llm::decisions::trace::settled(&f.persist).await;
    let records: Vec<HandedOn> = sqlx::query_as(
        "SELECT r.applied, r.composed #>> '{verdict,verdict}', e.overridden_by
           FROM decisions.records r
           JOIN decisions.attempts a ON a.record_id = r.id
           JOIN decisions.effects e ON e.attempt_id = a.id
           JOIN decisions.items i ON i.id = e.item_id
          WHERE r.point = 'leaf_judge' AND i.question_key = 'criterion_1'",
    )
    .fetch_all(f.persist.pool())
    .await?;
    let handed_on = (
        "none".to_owned(),
        None,
        Some("left_to_the_model_judge".to_owned()),
    );
    assert_eq!(records, vec![handed_on; 2]);
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_failed_receipt_of_the_named_check_fails_the_report_without_asking_a_model()
-> anyhow::Result<()> {
    let Some(mut f) = fixture().await? else {
        return Ok(());
    };
    let check = "cargo test -p two";
    if let Some(criterion) = f.def.criteria.get_mut("C1") {
        criterion.check = check.to_owned();
    }
    let receipt = f.receipt(&f.run, (check, None), (100, "1 failed")).await?;
    f.persist
        .fleet()
        .finish_tree_check(receipt, Some(100), "1 failed", Some(&f.sha))
        .await?;
    let landed = crate::launch::fleet::events::CommitLanded {
        sha: f.sha.clone(),
        ..Default::default()
    };
    crate::launch::fleet::commit_landed::record(&f.persist, &f.run, ("P1", f.seat), landed)
        .await
        .map_err(anyhow::Error::msg)?;
    let server = stub_jev(200, noul_body(&[("criterion_1", 0.95)])).await;
    let decider = jev_decider(&server, &f.persist, POINT, DecisionMode::On);
    let model = Canned::new(Vec::new());
    let floor = Outcome::Passed { sha: f.sha.clone() };
    let report = f.report();
    judge_report_with(Some(&decider), &model, &f.persist, &f.def, (&report, floor)).await?;
    assert_eq!(model.calls(), 0);
    assert_eq!(server.received_requests().await.map(|r| r.len()), Some(0));
    let verdicts = f.verdicts().await?;
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    assert_eq!(verdicts[0].payload["passed"], false);
    let mail = f.inbox().await?;
    let named = format!("receipt {receipt}: `{check}`");
    assert!(mail.iter().any(|body| body.contains(&named)), "{mail:?}");
    f.db.cleanup().await?;
    Ok(())
}
