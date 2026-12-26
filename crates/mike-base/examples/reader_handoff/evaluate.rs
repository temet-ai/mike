use std::collections::BTreeMap;

use mike_base::llm::decisions::learning::case::Inputs;
use mike_base::llm::decisions::learning::compare::{Comparison, Pair, compare, doubt_after};
use serde_json::{Value, json};

use super::verified::{Bundle, Example};

#[derive(Default)]
struct Matches {
    representative: Vec<Pair>,
    restricted: Vec<Pair>,
    raw: Vec<Pair>,
    answered: usize,
    missing_input: usize,
    forbidden: usize,
}

fn decision<'a>(bundle: &Bundle, choice: Option<(&'a str, f64)>) -> Option<&'a str> {
    let (answer, chance) = choice?;
    let candidate = &bundle.candidate;
    let policy = &candidate.policy;
    let required = candidate
        .decides_from?
        .max(policy.min_confidence.unwrap_or_default());
    (!policy.whole_call
        && chance >= required
        && policy.cutoffs.as_ref()?.lets_through(answer, chance))
    .then_some(answer)
}

fn assess(bundle: &Bundle, examples: &[Example]) -> Matches {
    let mut matches = Matches::default();
    let mut groups = BTreeMap::new();
    let policy = &bundle.candidate.policy;
    for example in examples {
        let next = groups.len();
        let group = *groups.entry(&example.group_key).or_insert(next);
        let best = bundle.scores.get(&example.id).and_then(|s| s.best());
        let applied = decision(bundle, best);
        matches.missing_input += usize::from(best.is_none());
        matches.answered += usize::from(applied.is_some());
        if applied.is_some_and(|answer| policy.never_allowed(&example.target, answer).is_some()) {
            matches.forbidden += 1;
        }
        let mut pair = Pair {
            group,
            target: example.target.clone(),
            kind: example.target.clone(),
            before: example.incumbent.clone(),
            after: best.map(|(answer, _)| answer.to_owned()),
        };
        matches.raw.push(pair.clone());
        pair.after = applied.map(str::to_owned).or_else(|| pair.before.clone());
        if example.whole_point {
            matches.representative.push(pair);
        } else {
            matches.restricted.push(pair);
        }
    }
    matches
}

impl Matches {
    fn counts(&self) -> Value {
        json!({
            "cases": self.raw.len(),
            "scored": self.raw.len() - self.missing_input,
            "above_threshold": self.answered,
            "deferred": self.raw.len() - self.answered,
            "forbidden_errors": self.forbidden,
        })
    }
}

fn insufficient(
    bundle: &Bundle,
    calibration: &Comparison,
    compared: &Comparison,
) -> Vec<&'static str> {
    let p = &bundle.candidate.policy;
    let mut reasons = Vec::new();
    if bundle.training.values().any(|n| *n < p.class_examples()) {
        reasons.push("too few training examples for an answer");
    }
    if calibration.pairs < p.class_examples().max(20)
        || calibration.groups < 2
        || calibration.missing > 0
        || calibration.by_answer.len() < 2
    {
        reasons.push("too few representative calibration pairs");
    }
    if compared.groups < p.test_groups() || compared.missing > 0 {
        reasons.push("incomplete paired test or too few independent groups");
    }
    if p.needs_proof_on().iter().any(|&answer| {
        compared
            .by_answer
            .get(answer)
            .is_none_or(|c| c.cases < p.proving_cases())
    }) {
        reasons.push("too few cases of a protected answer");
    }
    reasons
}

fn quality(
    bundle: &Bundle,
    test: &Matches,
    compared: &Comparison,
    commonest: &Comparison,
) -> Vec<&'static str> {
    let p = &bundle.candidate.policy;
    let mut reasons = Vec::new();
    if test.forbidden > 0 {
        reasons.push("a forbidden answer reached the caller threshold");
    }
    if !compared.worse_answers(p).is_empty() {
        reasons.push("an answer lost more correct decisions than allowed");
    }
    if commonest.gain <= 0.0 {
        reasons.push("the reader failed to beat the most common training answer");
    }
    if commonest.pairs >= 50 && commonest.pairs == commonest.after_right {
        reasons.push("perfect test score requires an independent leakage check");
    }
    if compared.gain_low <= p.min_gain || compared.chance_of_luck > (1.0 - compared.certainty) / 2.0
    {
        reasons.push("no reliable gain above the required margin");
    }
    reasons
}

fn coverage(bundle: &Bundle, calibration: &Matches, test: &Matches) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    if bundle.settings.held_back {
        reasons.push("the original study was held back");
    }
    if bundle.settings.active_artifact_id.is_some() {
        reasons.push("a fitted incumbent needs a fresh matched replay");
    }
    if bundle.reserved > 0 {
        reasons.push("test-only examples still require an independent regression check");
    }
    if bundle.candidate.decides_from.is_none() || test.answered == 0 {
        reasons.push("no supported threshold produced an answer");
    }
    if calibration.missing_input + test.missing_input > 0 {
        reasons.push("missing scores on held-out examples");
    }
    if calibration.forbidden > 0 {
        reasons.push("a forbidden answer passed during calibration");
    }
    reasons
}

// Match raw scores before either model's answer threshold. Neither side
// gets credit for falling back to the answer recorded in the original turn.
fn against_compact(bundle: &Bundle, test: &Matches) -> Option<Value> {
    let compact = bundle.compact.as_ref()?;
    let mut above_threshold = 0;
    let mut available = 0;
    let mut pairs = Vec::with_capacity(test.raw.len());
    for (example, pair) in bundle.test.iter().zip(&test.raw) {
        let score = compact
            .inputs
            .get(&example.id)
            .and_then(Inputs::of)
            .and_then(|inputs| compact.model.tell(&inputs));
        available += usize::from(score.is_some());
        above_threshold += usize::from(score.as_ref().is_some_and(|s| compact.model.decides(s)));
        pairs.push(Pair {
            before: score.map(|s| s.answer),
            ..pair.clone()
        });
    }
    let compared = compare(
        &pairs,
        &bundle.candidate.policy.error_costs,
        doubt_after(bundle.settings.looks),
        bundle.seed,
    );
    Some(json!({
        "compact_digest": compact.digest,
        "compact_scored": available,
        "compact_above_threshold": above_threshold,
        "reader_against_compact": compared,
    }))
}

pub(super) fn report(bundle: &Bundle) -> Value {
    let c = &bundle.candidate;
    let calibration = assess(bundle, &bundle.calibration);
    let test = assess(bundle, &bundle.test);
    let doubt = doubt_after(bundle.settings.looks);
    let versus = |pairs: &[Pair]| compare(pairs, &c.policy.error_costs, doubt, bundle.seed);
    let usual = bundle
        .training
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(a, _)| a);
    let against_commonest: Vec<Pair> = test
        .raw
        .iter()
        .map(|pair| Pair {
            before: usual.cloned(),
            ..pair.clone()
        })
        .collect();
    let commonest = versus(&against_commonest);
    let calibration_pairs = versus(&calibration.representative);
    let compared = versus(&test.representative);
    let mut gaps = insufficient(bundle, &calibration_pairs, &compared);
    gaps.extend(quality(bundle, &test, &compared, &commonest));
    gaps.extend(coverage(bundle, &calibration, &test));
    json!({
        "shadow_only": true,
        "decision": "kept",
        "reason": "Reader serving, deadline, fallback and reversal have no live verification.",
        "enabled": bundle.settings.enabled,
        "artifact_digest": bundle.artifact,
        "manifest_digest": c.manifest_digest,
        "run_id": c.run_id,
        "point": c.point, "variant": c.variant, "axis": c.axis,
        "reader": c.reader,
        "temperature": c.temperature,
        "decides_from": c.decides_from,
        "policy": c.policy,
        "training_by_answer": bundle.training,
        "calibration": calibration.counts(),
        "calibration_on_representative_cases": calibration_pairs,
        "test": test.counts(),
        "compared": compared,
        "compared_on_part_of_the_point": versus(&test.restricted),
        "reader_alone": versus(&test.raw),
        "raw_context_comparison": against_compact(bundle, &test),
        "against_commonest": commonest,
        "reserved_not_scored": bundle.reserved,
        "additional_holds": gaps,
    })
}
