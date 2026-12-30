#!/usr/bin/env python3
"""Export one verified comparison to the offline policy evaluator through a private pipe."""
import argparse
import hashlib
import json
import math
import os
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

import artifacts
import cohort
import reader
from cohort import Unavailable
from questions import TRAINS_ONLY

FORMAT = "mike-language-handoff-1"


def threshold(calibration, predictions, policy):
    """Mirror the cost and veto rules in learning/floor.rs. Abstain without validation."""
    cutoffs = policy.get("cutoffs")
    if not cutoffs or policy.get("whole_call"):
        return None
    seen = []
    for row in calibration:
        if row.incumbent is None:
            continue
        chances = predictions[row.id]
        best = max(chances, key=chances.get)
        seen.append((row.target, row.incumbent, best, chances[best]))
    if len(seen) < 20:
        return None
    costs = policy["error_costs"]
    protected = policy["protected"]
    least = policy.get("min_confidence") or 0.0
    steps = sorted(p for _, _, _, p in seen)[::math.ceil(len(seen) / 40)]
    winning, best_cost = None, math.inf
    for start in [0.0, *steps]:
        start = max(start, least)
        cost, veto, answered = 0.0, False, 0
        effect = defaultdict(list)
        for target, before, best, confidence in seen:
            reaches = confidence > cutoffs.get(best, cutoffs.get("*", 1.0))
            decides = reaches and confidence >= start
            answer = best if decides else before
            answered += int(decides)
            if answer != target:
                if decides and (target in policy["critical"] or answer in policy["never_wrongly"]):
                    veto = True
                cost += costs.get(target, 1.0)
            effect[target].append(int(answer == target) - int(before == target))
        for label, gains in effect.items():
            limit = policy.get("min_gain", 0.0) * len(gains) if protected is None else (0 if label in protected else math.inf)
            if -sum(gains) > limit:
                veto = True
        if not veto and answered and cost < best_cost:
            winning, best_cost = start, cost
    return winning


def compact(run, checked):
    """Keep native weights and test inputs only in memory and in the private pipe."""
    head = run.get("context_head")
    if not head:
        return None
    inputs = {str(row["id"]): row["context_inputs"] for row, part in checked if part == "test"}
    return cohort.canonical(dict(head, inputs=inputs))


def create(run, report, chosen, predictions, checked):
    name = report["validation_winner"]
    rows = [{"example_id": e.id, "partition": e.part, "input_digest": cohort.digest(e.spans),
             "probabilities": predictions[e.id]} for e in chosen if e.part in {"calibration", "test"}]
    calibration = [e for e in chosen if e.part == "calibration"]
    fields = ("point", "variant", "axis", "manifest_digest", "policy")
    output = {k: run[k] for k in fields}
    payload = compact(run, checked)
    if payload is not None:
        output["compact_digest"] = hashlib.sha256(payload).hexdigest()
    output.update({k: report[k] for k in ("code_digest", "evidence_digest", "base_digest", "classes")})
    return dict(output, format=FORMAT, shadow_only=True, run_id=run["id"], reader=name,
                examples_digest=cohort.digest([project(run["variant"], row) for row, _ in checked]),
                temperature=report["scores"][name]["temperature"],
                decides_from=threshold(calibration, predictions, run["policy"]), rows=rows)


def comparison(doc, data, examples, run):
    if (hashlib.sha256(data).hexdigest() != doc["handoff_digest"] or doc["vector_scope"] != "as_of"):
        raise Unavailable("The comparison digest or vector scope is unsuitable")
    candidate = json.loads(data)
    rows = candidate["rows"]
    predictions = {r["example_id"]: r["probabilities"] for r in rows}
    if len(predictions) != len(rows) or not predictions:
        raise Unavailable("Expected distinct held-out predictions")
    chosen = []
    for row, partition in examples:
        if row["id"] not in predictions:
            continue
        if partition == "train" or row["source"] in {"blind_check_hard", *TRAINS_ONLY}:
            raise Unavailable("Ineligible comparison row")
        scores = predictions[row["id"]]
        if (sorted(scores) != doc["classes"]
                or not all(type(p) is float and 0 <= p <= 1 for p in scores.values())
                or not math.isclose(sum(scores.values()), 1.0, abs_tol=1e-9)):
            raise Unavailable("Invalid calibrated probabilities")
        fields = cohort.spans_for(doc["variant"], row["spans"])
        chosen.append(cohort.Example(row["id"], partition, row["group_key"], row["target"],
                                     row["incumbent"], fields, None, source=row["source"]))
    if create(run, doc, chosen, predictions, examples) != candidate:
        raise Unavailable("The comparison does not match this artifact and its examples")


def project(variant, row):
    result = {k: row[k] for k in ("id", "group_key", "family", "target", "incumbent", "whole_point")}
    try:
        result["input_digest"] = cohort.digest(cohort.spans_for(variant, row["spans"]))
    except Unavailable:
        result["input_digest"] = None
    return result


def export(key, base, pause_file, seconds):
    budget = reader.Budget(seconds, pause_file)
    budget()
    doc, directory = artifacts.open_manifest(key)
    if reader.verify_files(base, budget) != doc["base_digest"]:
        raise Unavailable("The model base has changed")
    for name in doc["weights"]:
        budget()
        artifacts.weights(doc, directory, name)
    manifest = (directory / "manifest.json").read_bytes()
    data = (directory / "handoff.json").read_bytes()
    if hashlib.sha256(manifest).hexdigest() != key or doc["code_digest"] != artifacts.code_digest():
        raise Unavailable("The model or reader changed during verification")
    run, rows, settings = cohort.read_run(doc["id"], settings=True)
    if (run["id"] != settings["latest_run_id"]
            or settings["policy"] is not None and run["policy"] != settings["policy"]
            or settings.get("enabled") is False or doc["evidence_digest"] != cohort.digest([run, rows])):
        raise Unavailable("The candidate is disabled, its policy changed or the evidence has changed")
    checked = cohort.validate(run, rows)
    comparison(doc, data, checked, run)
    payload = compact(run, checked)
    public_run = {k: v for k, v in run.items() if k != "context_head"}
    settings.setdefault("enabled", None)
    examples = [project(run["variant"], row) for row, _ in checked]
    budget()
    return dict(artifact_digest=key, manifest_json=manifest.decode(), handoff_json=data.decode(),
                run=public_run, examples=examples, settings=settings,
                compact_json=payload.decode() if payload else None)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("digest")
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--seconds", type=int, default=600)
    options = parser.parse_args()
    try:
        os.nice(10)
        result = export(options.digest, options.base, Path.home() / ".pause-decider-fit", options.seconds)
        print(json.dumps(result, allow_nan=False, separators=(",", ":")))
    except Unavailable as exc:
        sys.exit(str(exc))
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError, ImportError) as exc:
        sys.exit(f"Comparison unavailable ({type(exc).__name__})")
