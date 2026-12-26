use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use mike_base::llm::decisions::learning::model::{Kind, Model};
use mike_base::llm::decisions::learning::policy::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    artifact_digest: String,
    manifest_json: String,
    compact_json: Option<String>,
    handoff_json: String,
    settings: Settings,
    run: Run,
    examples: Vec<Example>,
}

#[derive(Deserialize)]
pub(super) struct Settings {
    policy: Option<Policy>,
    latest_run_id: i64,
    pub(super) enabled: Option<bool>,
    pub(super) held_back: bool,
    pub(super) active_artifact_id: Option<i64>,
    pub(super) looks: usize,
}

#[derive(Deserialize)]
struct Run {
    id: i64,
    point: String,
    variant: String,
    axis: String,
    policy: Policy,
    manifest_digest: String,
    windows: Value,
    finished_at: String,
    train_ids: Vec<i64>,
    calibration_ids: Vec<i64>,
    test_ids: Vec<i64>,
    reserved: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Example {
    family: Option<String>,
    pub(super) group_key: String,
    pub(super) id: i64,
    pub(super) incumbent: Option<String>,
    input_digest: Option<String>,
    pub(super) target: String,
    pub(super) whole_point: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    format: String,
    shadow_only: bool,
    pub(super) run_id: i64,
    pub(super) point: String,
    pub(super) variant: String,
    pub(super) axis: String,
    pub(super) policy: Policy,
    pub(super) manifest_digest: String,
    pub(super) reader: String,
    pub(super) temperature: f64,
    pub(super) decides_from: Option<f64>,
    classes: Vec<String>,
    code_digest: String,
    base_digest: String,
    evidence_digest: String,
    examples_digest: String,
    compact_digest: Option<String>,
    rows: Vec<Prediction>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Partition {
    Train,
    Calibration,
    Test,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Prediction {
    example_id: i64,
    partition: Partition,
    input_digest: String,
    probabilities: BTreeMap<String, f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Compact {
    pub(super) digest: String,
    pub(super) model: Model,
    pub(super) inputs: BTreeMap<i64, Value>,
}

impl Compact {
    fn verified(input: &Envelope, candidate: &Candidate) -> Result<Option<Self>> {
        let Some(payload) = &input.compact_json else {
            ensure!(
                candidate.compact_digest.is_none(),
                "missing compact comparison"
            );
            return Ok(None);
        };
        ensure!(
            candidate.compact_digest == Some(digest(payload.as_bytes())),
            "different compact inputs"
        );
        let reader: Self = serde_json::from_str(payload)?;
        let model = &reader.model;
        ensure!(
            model.fault().is_none()
                && model.digest() == reader.digest
                && matches!(model.kind, Kind::YesNo | Kind::Fixed)
                && model.answers == candidate.classes
                && model
                    .inputs
                    .iter()
                    .any(|i| i.always && i.name.starts_with("gemma128_v1.")),
            "invalid compact head"
        );
        let expected: BTreeSet<_> = input.run.test_ids.iter().copied().collect();
        ensure!(
            reader.inputs.keys().copied().eq(expected),
            "different compact cohort"
        );
        Ok(Some(reader))
    }
}

pub(super) struct Bundle {
    pub(super) compact: Option<Compact>,
    pub(super) artifact: String,
    pub(super) candidate: Candidate,
    pub(super) settings: Settings,
    pub(super) training: BTreeMap<String, usize>,
    pub(super) calibration: Vec<Example>,
    pub(super) test: Vec<Example>,
    pub(super) reserved: usize,
    pub(super) scores: BTreeMap<i64, Prediction>,
    pub(super) seed: u64,
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn validate_run(envelope: &Envelope, manifest: &Value, model: &Candidate) -> Result<()> {
    let r = &envelope.run;
    let s = &envelope.settings;
    ensure!(
        r.id > 0 && r.id == s.latest_run_id && r.id == model.run_id,
        "superseded run"
    );
    ensure!(s.enabled != Some(false), "comparison disabled");
    ensure!(r.policy == model.policy, "policy changed");
    ensure!(
        r.point == model.point
            && r.variant == model.variant
            && r.axis == model.axis
            && r.manifest_digest == model.manifest_digest,
        "different question or run manifest"
    );
    ensure!(
        manifest["id"] == r.id
            && manifest["point"] == r.point
            && manifest["variant"] == r.variant
            && manifest["axis"] == r.axis
            && manifest["manifest_digest"] == r.manifest_digest
            && manifest["windows"] == r.windows
            && manifest["finished_at"] == r.finished_at,
        "artifact belongs to another run"
    );
    let original: Policy = serde_json::from_value(manifest["policy"].clone())?;
    ensure!(
        original == r.policy && s.policy.as_ref().unwrap_or(&Policy::default()) == &original,
        "unexpected policy in artifact"
    );
    ensure!(
        model.examples_digest == digest(&serde_json::to_vec(&envelope.examples)?),
        "evidence differs from the scored cohort"
    );
    Ok(())
}

fn validate_model(manifest: &Value, model: &Candidate) -> Result<()> {
    ensure!(
        manifest["format"] == "mike-language-2"
            && manifest["shadow_only"] == true
            && manifest["vector_scope"] == "as_of"
            && model.format == "mike-language-handoff-1"
            && model.shadow_only,
        "expected a shadow comparison with inputs known at decision time"
    );
    for (name, value) in [
        ("manifest_digest", &model.manifest_digest),
        ("code_digest", &model.code_digest),
        ("base_digest", &model.base_digest),
        ("evidence_digest", &model.evidence_digest),
    ] {
        ensure!(
            is_digest(value) && manifest[name] == *value,
            "mismatched {name}"
        );
    }
    ensure!(
        matches!(model.reader.as_str(), "frozen" | "tuned" | "stored")
            && manifest["validation_winner"] == model.reader
            && manifest["weights"][&model.reader]
                .as_str()
                .is_some_and(is_digest),
        "not the reader selected during validation"
    );
    ensure!(
        model.temperature > 0.0
            && manifest["scores"][&model.reader]["temperature"].as_f64() == Some(model.temperature)
            && model.decides_from.is_none_or(|p| (0.0..=1.0).contains(&p)),
        "invalid calibration"
    );
    ensure!(
        model.classes.len() >= 2
            && model.classes.is_sorted_by(|a, b| a < b)
            && manifest["classes"] == serde_json::to_value(&model.classes)?,
        "invalid answer list"
    );
    Ok(())
}

impl Prediction {
    fn validate(&self, example: &Example, part: Partition, classes: &[String]) -> Result<()> {
        ensure!(
            self.partition == part && part != Partition::Train,
            "wrong partition"
        );
        ensure!(
            is_digest(&self.input_digest)
                && Some(&self.input_digest) == example.input_digest.as_ref(),
            "different input from the one scored"
        );
        let scores = &self.probabilities;
        ensure!(scores.keys().eq(classes), "answer set changed");
        ensure!(
            scores.values().all(|p| (0.0..=1.0).contains(p))
                && (scores.values().sum::<f64>() - 1.0).abs() <= 1e-9,
            "invalid probabilities"
        );
        Ok(())
    }

    pub(super) fn best(&self) -> Option<(&str, f64)> {
        self.probabilities
            .iter()
            .rev()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(answer, p)| (answer.as_str(), *p))
    }
}

fn assign(run: &Run) -> Result<BTreeMap<i64, Partition>> {
    let mut parts = BTreeMap::new();
    for (ids, part) in [
        (&run.train_ids, Partition::Train),
        (&run.calibration_ids, Partition::Calibration),
        (&run.test_ids, Partition::Test),
    ] {
        ensure!(!ids.is_empty(), "empty partition");
        for &id in ids {
            ensure!(
                id > 0 && parts.insert(id, part).is_none(),
                "duplicate or invalid example"
            );
        }
    }
    Ok(parts)
}

impl Bundle {
    fn split(&mut self, examples: Vec<Example>, mut parts: BTreeMap<i64, Partition>) -> Result<()> {
        let mut groups = BTreeMap::new();
        let classes: BTreeSet<_> = self.candidate.classes.iter().collect();
        for e in examples {
            let part = parts
                .remove(&e.id)
                .context("duplicate or unexpected evidence")?;
            ensure!(classes.contains(&e.target), "unseen target in cohort");
            ensure!(
                !e.group_key.trim().is_empty()
                    && e.family.as_ref().is_none_or(|f| f == &e.group_key),
                "invalid group"
            );
            ensure!(
                *groups.entry(e.group_key.clone()).or_insert(part) == part,
                "group crosses partitions"
            );
            if let Some(score) = self.scores.get(&e.id) {
                score.validate(&e, part, &self.candidate.classes)?;
            }
            match part {
                Partition::Train => *self.training.entry(e.target).or_default() += 1,
                Partition::Calibration => self.calibration.push(e),
                Partition::Test => self.test.push(e),
            }
        }
        ensure!(parts.is_empty(), "missing evidence");
        ensure!(
            self.training.keys().eq(&self.candidate.classes),
            "training classes differ"
        );
        Ok(())
    }
}

pub(super) fn read(bytes: &[u8], artifact: &str) -> Result<Bundle> {
    let input: Envelope = serde_json::from_slice(bytes).context("invalid comparison envelope")?;
    ensure!(
        input.artifact_digest == artifact && digest(input.manifest_json.as_bytes()) == artifact,
        "unexpected artifact"
    );
    let manifest: Value = serde_json::from_str(&input.manifest_json)?;
    ensure!(
        manifest["handoff_digest"] == digest(input.handoff_json.as_bytes()),
        "prediction digest mismatch"
    );
    let mut candidate: Candidate = serde_json::from_str(&input.handoff_json)?;
    validate_run(&input, &manifest, &candidate)?;
    validate_model(&manifest, &candidate)?;
    let compact = Compact::verified(&input, &candidate)?;
    let seed = u64::from_str_radix(&candidate.manifest_digest[..16], 16)?;
    let mut scores = BTreeMap::new();
    let ids = assign(&input.run)?;
    for row in std::mem::take(&mut candidate.rows) {
        ensure!(
            ids.contains_key(&row.example_id),
            "prediction from another cohort"
        );
        ensure!(
            scores.insert(row.example_id, row).is_none(),
            "duplicate prediction"
        );
    }
    let mut bundle = Bundle {
        compact,
        artifact: input.artifact_digest,
        settings: input.settings,
        candidate,
        training: BTreeMap::new(),
        calibration: Vec::new(),
        test: Vec::new(),
        reserved: input.run.reserved,
        scores,
        seed,
    };
    bundle.split(input.examples, ids)?;
    Ok(bundle)
}
