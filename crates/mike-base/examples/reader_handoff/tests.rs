use anyhow::{Context, Result};
use mike_base::llm::decisions::learning::cutoffs::Cutoffs;
use mike_base::llm::decisions::learning::policy::Policy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{compare, verified};

fn sha(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

fn example(id: i64, target: &str, before: Option<&str>, whole: bool) -> Value {
    json!({
        "family": null, "group_key": format!("session:{id}"), "id": id,
        "incumbent": before, "input_digest": "f".repeat(64),
        "target": target, "whole_point": whole,
    })
}

fn score(id: i64, part: &str, yes: f64) -> Value {
    json!({
        "example_id": id, "partition": part, "input_digest": "f".repeat(64),
        "probabilities": {"false": 1.0 - yes, "true": yes},
    })
}

fn fixture(change: impl FnOnce(&mut Value, &mut Value)) -> Value {
    let policy = Policy {
        cutoffs: Some(sqlx::types::Json(Cutoffs::of(&[("*", 0.75)]))),
        never_wrongly: vec!["true".to_owned()],
        ..Policy::default()
    };
    let run = json!({
        "id": 3, "point": "turn_judge", "variant": "turn_judge_stop_v1",
        "axis": "check_happened", "manifest_digest": "a".repeat(64),
        "policy": policy, "windows": {}, "finished_at": "2026-02-03T12:00:00Z",
        "train_ids": [1,2], "calibration_ids": [3], "test_ids": [4,5,6,7,8], "reserved": 0,
    });
    let mut examples = json!([
        example(1, "true", None, false),
        example(2, "false", None, false),
        example(3, "false", Some("false"), true),
        example(4, "true", Some("false"), true),
        example(5, "false", Some("false"), true),
        example(6, "false", Some("false"), false),
        example(7, "true", None, true),
        example(8, "false", Some("true"), true),
    ]);
    let mut model = json!({
        "run_id": 3, "format": "mike-language-handoff-1", "shadow_only": true,
        "point": run["point"], "variant": run["variant"], "axis": run["axis"],
        "policy": policy, "manifest_digest": run["manifest_digest"], "reader": "frozen",
        "temperature": 1.0, "decides_from": 0.75, "classes": ["false","true"],
        "code_digest": "b".repeat(64), "base_digest": "c".repeat(64),
        "evidence_digest": "d".repeat(64),
        "rows": [score(3,"calibration",0.05), score(4,"test",0.9), score(5,"test",0.75),
                 score(6,"test",0.8), score(7,"test",0.95)],
    });
    change(&mut model, &mut examples);
    model["examples_digest"] = json!(sha(&examples));
    let mut manifest = run.clone();
    for key in ["classes", "base_digest", "code_digest", "evidence_digest"] {
        manifest[key] = model[key].clone();
    }
    manifest["format"] = json!("mike-language-2");
    manifest["shadow_only"] = json!(true);
    manifest["vector_scope"] = json!("as_of");
    manifest["validation_winner"] = json!("frozen");
    manifest["weights"] = json!({"frozen": "e".repeat(64)});
    manifest["scores"] = json!({"frozen": {"temperature": 1.0}});
    manifest["handoff_digest"] = json!(sha(&model));
    json!({
        "artifact_digest": sha(&manifest), "manifest_json": manifest.to_string(),
        "handoff_json": model.to_string(), "run": run, "examples": examples,
        "settings": {"policy": policy, "latest_run_id": 3, "held_back": false,
                     "active_artifact_id": null, "enabled": null, "looks": 0},
    })
}

fn check(input: &Value) -> Result<Value> {
    let id = input["artifact_digest"].as_str().context("no artifact")?;
    compare(&serde_json::to_vec(input)?[..], id)
}

#[test]
fn cutoff_ties_and_missing_scores_use_the_original_answer() -> Result<()> {
    let report = check(&fixture(|_, _| {}))?;
    assert_eq!(report["decision"], "kept");
    assert_eq!(report["test"]["cases"], 5);
    assert_eq!(report["test"]["scored"], 4);
    assert_eq!(report["test"]["forbidden_errors"], 1);
    assert_eq!(report["test"]["deferred"], 2);
    assert_eq!(report["compared"]["wins"], 1);
    assert_eq!(report["compared"]["missing"], 1);
    assert_eq!(report["compared"]["ties"], 2);
    assert_eq!(report["compared_on_part_of_the_point"]["losses"], 1);
    assert!(!report.to_string().contains("session:"));
    Ok(())
}

#[test]
fn superseded_disabled_and_modified_handoffs_are_refused() {
    let original = fixture(|_, _| {});
    for (field, value) in [
        ("enabled", json!(false)),
        ("latest_run_id", json!(4)),
        ("policy", json!(Policy::default())),
    ] {
        let mut input = original.clone();
        input["settings"][field] = value;
        assert!(check(&input).is_err());
    }
    let mut altered = original.clone();
    altered["examples"][3]["target"] = json!("false");
    assert!(check(&altered).is_err());
    altered = original.clone();
    altered["handoff_json"] = json!("{}");
    assert!(check(&altered).is_err());
    assert!(verified::read(original.to_string().as_bytes(), &"0".repeat(64)).is_err());
}

#[test]
fn mismatched_inputs_groups_and_invalid_probabilities_are_refused() {
    let bad = |change: fn(&mut Value, &mut Value)| assert!(check(&fixture(change)).is_err());
    bad(|m, _| m["rows"][0]["example_id"] = json!(1));
    bad(|m, _| m["rows"][1]["example_id"] = json!(5));
    bad(|m, _| m["rows"][1]["partition"] = json!("calibration"));
    bad(|m, _| m["rows"][1]["input_digest"] = json!("1".repeat(64)));
    bad(|m, _| m["rows"][1]["probabilities"]["false"] = json!(0.9));
    bad(|m, _| m["rows"][1]["probabilities"]["other"] = json!(0.0));
    bad(|_, e| e[4]["group_key"] = json!("session:1"));
    bad(|_, e| e[4]["family"] = json!("session:1"));
    bad(|_, e| e[4]["id"] = json!(4));
}

#[test]
fn compact_reader_scores_the_same_test_and_rejects_changes() -> Result<()> {
    use mike_base::llm::decisions::learning::model::Model;

    let feature = "gemma128_v1.prompt.000";
    let model: Model = serde_json::from_value(json!({
        "kind": "yes_no", "answers": ["false", "true"],
        "inputs": [{"name": feature, "always": true, "low": -1, "high": 1, "spread": 1}],
        "weights": [[3.0]], "base": [0.0], "temperature": 1.0, "decides_from": 0.9,
        "cutoffs": {"*": 0.75},
    }))?;
    let payload = json!({
        "digest": model.digest(), "model": model,
        "inputs": {"4": {(feature): -1.0}, "5": {(feature): 0.1}, "6": {}, "7": {(feature): 1.0}, "8": {}},
    });
    let mut envelope = fixture(|candidate, _| candidate["compact_digest"] = json!(sha(&payload)));
    assert!(check(&envelope).is_err());
    envelope["compact_json"] = json!(payload.to_string());
    let report = check(&envelope)?;
    let comparison = &report["raw_context_comparison"];
    assert_eq!(comparison["compact_scored"], 3);
    assert_eq!(comparison["compact_above_threshold"], 2);
    assert_eq!(comparison["reader_against_compact"]["pairs"], 3);
    assert_eq!(comparison["reader_against_compact"]["missing"], 2);
    assert_eq!(comparison["reader_against_compact"]["wins"], 1);
    assert!(!report.to_string().contains(feature));
    let mut changed = payload;
    changed["model"]["weights"][0][0] = json!(-3.0);
    envelope["compact_json"] = json!(changed.to_string());
    assert!(check(&envelope).is_err());
    envelope = fixture(|candidate, _| candidate["compact_digest"] = json!(sha(&changed)));
    envelope["compact_json"] = json!(changed.to_string());
    assert!(check(&envelope).is_err());
    Ok(())
}
