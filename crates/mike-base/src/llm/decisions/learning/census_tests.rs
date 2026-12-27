use std::collections::BTreeSet;

use super::case::{Evidence, grouped};
use super::census::Census;
use super::evidence_store::Today;
use super::made_up_cases::yes_no;
use super::offered::Offered;
use super::policy::Policy;
use super::population::Opportunity;
use super::reading::Reader;
use super::study::{Decision, Setting, Study, plan, study};

fn observed(count: i64) -> (Vec<Evidence>, Census) {
    let mut rows = yes_no(count, 0.6);
    let mut live = Census::default();
    for row in &mut rows {
        row.whole_point = false;
        live.items.push(Opportunity {
            item_id: row.id,
            item_key: row.item_key.clone(),
            group_keys: vec![row.group_key.clone()],
            first_asked_at: row.decided_at,
            example_id: Some(row.id),
            answer: row.incumbent.clone(),
            effective: row.incumbent.clone(),
            status: Some("delivered".into()),
            yes_no: true,
        });
    }
    (rows, live)
}

fn assess(rows: &[Evidence], live: Census, reader: Reader) -> anyhow::Result<Study> {
    let cases = grouped(rows, &BTreeSet::new(), live);
    let setting = Setting {
        reader,
        policy: &Policy::default(),
        in_force: None,
        looks: 0,
    };
    let plan = plan(&cases, setting.policy).ok_or_else(|| anyhow::anyhow!("no plan"))?;
    let found = study(&cases, &setting).ok_or_else(|| anyhow::anyhow!("no study"))?;
    assert_eq!(plan.manifest_digest, found.manifest_digest);
    Ok(found)
}

#[test]
fn observed_sessions_can_prove_a_gain_without_reviews() -> anyhow::Result<()> {
    let (rows, mut live) = observed(600);
    let found = assess(&rows, live.clone(), Reader::OneAnswer)?;
    assert_eq!(found.decision, Decision::Better, "{}", found.reason);
    let all = &found.metrics["live_test"];
    assert_eq!(all["eligible"], found.test_ids.len());
    assert_eq!(all["paired"], found.metrics["compared"]["pairs"]);
    assert_eq!(all["worst_case"]["unknown"], 0);

    let last = live
        .items
        .last_mut()
        .ok_or_else(|| anyhow::anyhow!("no items"))?;
    last.example_id = None;
    let one_missing = assess(&rows, live, Reader::OneAnswer)?;
    assert_ne!(one_missing.manifest_digest, found.manifest_digest);
    assert_eq!(one_missing.metrics["live_test"]["no_outcome"], 1);
    assert_eq!(
        one_missing.decision,
        Decision::Better,
        "{}",
        one_missing.reason
    );
    assert_eq!(
        one_missing.metrics["compared"]["pairs"],
        found.test_ids.len() - 1
    );
    Ok(())
}

#[test]
fn late_unknowns_protect_their_families_and_count_against_a_switch() -> anyhow::Result<()> {
    let (rows, mut live) = observed(600);
    for (i, item) in live.items.iter_mut().rev().take(32).enumerate() {
        item.example_id = None;
        item.item_key = format!("unknown:{i}");
        item.group_keys = vec![format!("family:{i}"), rows[i].group_key.clone()];
    }
    let found = assess(&rows, live, Reader::OneAnswer)?;
    assert_eq!(found.decision, Decision::Kept);
    assert_eq!(found.metrics["live_test"]["worst_case"]["unknown"], 32);
    assert!(found.train_ids.iter().all(|id| *id >= 32));
    assert!(found.metrics["compared"]["gain_low"].as_f64() > Some(0.02));
    assert!(found.model.is_some());
    Ok(())
}

#[test]
fn no_replay_or_call_context_cannot_certify_a_fallback() -> anyhow::Result<()> {
    let (rows, mut live) = observed(600);
    let last = live
        .items
        .last_mut()
        .ok_or_else(|| anyhow::anyhow!("no items"))?;
    last.effective = None;
    let found = assess(&rows, live, Reader::InItsCall(|_, _| None))?;
    assert_eq!(found.decision, Decision::Kept);
    assert_eq!(found.metrics["live_test"]["no_reference"], 1);
    assert_eq!(
        found.metrics["live_test"]["no_context"],
        found.test_ids.len() - 1
    );
    assert_eq!(found.metrics["compared"]["pairs"], 0);
    Ok(())
}

#[test]
fn sparse_test_groups_do_not_prevent_fitting_a_candidate() -> anyhow::Result<()> {
    let (rows, live) = observed(600);
    let mut recent = rows;
    for row in recent.iter_mut().rev().take(71) {
        row.family = Some("one project".into());
    }
    let found = assess(&recent, live, Reader::OneAnswer)?;
    assert_eq!(found.decision, Decision::Kept);
    assert!(found.model.is_some());
    assert_eq!(found.metrics["compared"]["groups"], 1);
    Ok(())
}

#[test]
fn live_aliases_join_late_groups_and_reserve_every_linked_example() {
    let (rows, mut live) = observed(3);
    live.items[0].group_keys.push("shared".into());
    live.items[1].group_keys.push("shared".into());
    live.items[2].item_key = "unknown".into();
    live.items[2].example_id = None;
    live.items[2].group_keys = vec!["new family".into(), rows[1].group_key.clone()];
    for name in ["item:unknown", "new family", "shared"] {
        let cases = grouped(&rows, &BTreeSet::from([name.to_owned()]), live.clone());
        assert_eq!(cases.census.groups, vec![cases.usable[0].group; 3]);
        assert!(cases.usable[0].reserved);
        assert!(cases.usable[1].reserved);
        assert!(!cases.usable[2].reserved);
    }
}

#[test]
fn measured_item_waits_for_its_own_replay_and_uses_its_own_question() -> anyhow::Result<()> {
    let (mut rows, mut live) = observed(2);
    let today = Today {
        model: "local".into(),
        as_replayed: "replayed local".into(),
    };
    for row in &mut rows {
        row.replayed = Some("sibling".into());
        row.answerer = Some("hint".into());
        row.ask = Some(serde_json::json!({"question_key":"hint"}));
        row.offered = Some(serde_json::json!({"type":"score"}));
    }
    let mut selected = rows[1].clone();
    selected.id = 2;
    selected.replayed = None;
    selected.incumbent = Some("old".into());
    selected.answerer = Some("old model".into());
    selected.ask = Some(serde_json::json!({"question_key":"actual"}));
    selected.offered = Some(serde_json::json!({"type":"yes_no"}));
    rows.push(selected);
    let mut fallback = rows[0].clone();
    fallback.id = 3;
    rows[0].replayed = None;
    rows.push(fallback);
    live.items[0].example_id = None;
    live.items[1].example_id = Some(2);
    live.items[1].status = None;
    let mut cases = grouped(&rows, &BTreeSet::new(), live);
    cases
        .census
        .attach(&mut cases.usable, &today, Reader::OneAnswer);
    assert_eq!(cases.usable[0].incumbent.as_deref(), Some("sibling"));
    let case = &cases.usable[1];
    assert_eq!(case.ask, rows[2].ask);
    assert_eq!(case.offered, Offered::YesNo);
    assert_eq!(case.incumbent, None);
    assert_eq!(case.answerer, None);
    let before = plan(&cases, &Policy::default()).ok_or_else(|| anyhow::anyhow!("no plan"))?;
    assert_eq!(before.wanted_from_today, [2]);

    cases.census.items[1].status = Some("replayed".into());
    cases.census.items[1].answer = Some("true".into());
    cases
        .census
        .attach(&mut cases.usable, &today, Reader::OneAnswer);
    assert_eq!(cases.usable[1].incumbent.as_deref(), Some("true"));
    assert_eq!(cases.usable[1].answerer.as_ref(), Some(&today.as_replayed));
    let after = plan(&cases, &Policy::default()).ok_or_else(|| anyhow::anyhow!("no plan"))?;
    assert!(after.wanted_from_today.is_empty());
    assert_ne!(before.manifest_digest, after.manifest_digest);
    Ok(())
}
