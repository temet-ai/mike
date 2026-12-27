"""An offline benchmark on the facts about turns whose text can still be verified.

The direct comparison needs the text of every example in a run. A short request
that followed a machine's turn can never supply it. This benchmark keeps the
run's split, leaves those examples out by name and compares the language readers
on the rest. It saves measurements only: no weights, no handoff. The main test
holds receipts. Facts about turns that a receipt left open are scored apart.
"""
import os
import tempfile
import time
from collections import Counter

import artifacts
import cohort
from cohort import PARTS, Refused, Unavailable
from questions import RECEIPTS, source_for

PROJECTION = "turn-facts-verified-2"
# Why text can be missing while the dialogue still has the digest it had at the
# decision and the label still has its proof. manifest.sql names every reason
# it finds. One that is not listed here refuses the whole benchmark.
STRUCTURAL = {
    "previous_turn_by_machine", "previous_turn_left_out", "previous_turn_reclassified",
    "previous_turn_author_unclear", "previous_turn_unsettled",
    "reclassified", "author_unclear", "project_moved", "start_request_unclear",
}
# Later embeddings and other models' answers take no part in this benchmark.
UNUSED = {"vectors", "replays", "incumbent", "context_inputs"}
RECHECK_SECONDS = 600


class Changed(Unavailable):
    """The frozen selection or its evidence is no longer what was compared."""


def applies(run):
    return source_for(run["point"], run["variant"], run["axis"]) == RECEIPTS


def summary(run):
    """Counts only. One example can have several reasons."""
    parts = {i: part for part in PARTS for i in run[part + "_ids"]}
    report = {part: {"examples": len(run[part + "_ids"]), "left_out": 0, "reasons": Counter(), "sources": Counter()}
              for part in PARTS}
    for row in run.get("left_out") or []:
        if row["id"] in parts:
            report[parts[row["id"]]]["left_out"] += 1
            report[parts[row["id"]]]["reasons"].update(row["reasons"])
            report[parts[row["id"]]]["sources"][row["source"]] += 1
    return report


def check(run, rows):
    """Validate every example of the run, then return those with verified text."""
    if not applies(run):
        raise Unavailable("Only turn receipts have a benchmark on verified text")
    left_out = run.get("left_out") or []
    changed = Counter(reason for row in left_out for reason in row["reasons"] or ["unexplained"]
                      if reason not in STRUCTURAL)
    if changed:
        raise Refused("Evidence changed or cannot be explained: "
                      + ", ".join(f"{reason} ({n})" for reason, n in sorted(changed.items())))
    # The original cutoffs, proofs and groups apply to the whole run.
    without = {row["id"] for row in left_out}
    checked = cohort.validate(dict(run, left_out=[]), [*rows, *left_out], omitted_ids=without)
    if not left_out:
        raise Unavailable("All text is verified. Use the direct comparison")
    return [(row, part) for row, part in checked if row["id"] not in without]


def selection(run, rows):
    """Everything the benchmark depends on, as digests and example IDs."""
    kept = check(run, rows)
    evidence = [{k: v for k, v in row.items() if k not in UNUSED} for row, _ in kept]
    parent = {k: run[k] for k in ("point", "variant", "axis", "manifest_digest", "windows",
                                  "train_ids", "calibration_ids", "test_ids")}
    return {
        "projection": PROJECTION, "manifest_digest": run["manifest_digest"],
        "selection_digest": cohort.digest([PROJECTION, parent, evidence, run["left_out"]]),
        "kept": {part: [row["id"] for row, p in kept if p == part] for part in PARTS},
    }


def path_for(run, create=False):
    root = artifacts.private_root(create=create) / "verified"
    if create:
        root.mkdir(mode=0o700, exist_ok=True)
    if root.is_symlink() or (root.exists() and root.stat().st_mode & 0o077):
        raise Unavailable("The frozen selections must be private")
    key = cohort.digest([PROJECTION, *(run[k] for k in ("point", "variant", "axis", "manifest_digest"))])
    return root / (key + ".json")


def hold(run, rows, freeze=False):
    """Compare with the frozen selection. The first fit on a manifest freezes it."""
    current = selection(run, rows)
    path = path_for(run, create=freeze)
    if freeze and not path.exists():
        with tempfile.NamedTemporaryFile(dir=path.parent) as tmp:
            tmp.write(cohort.canonical(current))
            tmp.flush()
            os.fsync(tmp.fileno())
            os.link(tmp.name, path)
    if path.exists() and path.read_bytes() != cohort.canonical(current):
        raise Changed("The frozen selection or its evidence changed. Wait for the next trainer manifest")
    return current


def confirm(run, rows, projection_digest):
    if not path_for(run).exists() or hold(run, rows)["selection_digest"] != projection_digest:
        raise Changed("This benchmark has no matching frozen selection")


def recheck(report):
    """Prove a finished benchmark's run, selection and receipts again before it is relied on."""
    # A failed read says nothing about the evidence, so it is not a change.
    run, rows = cohort.read_run(report["id"])
    try:
        confirm(run, rows, report["projection_digest"])
    except Unavailable as exc:
        raise Changed(str(exc)) from exc


def training_groups(examples):
    """Count only families retained after text and token checks."""
    return {cohort.digest(e.group) for e in examples if e.part == "train"}


def public(report):
    """Group digests belong in the worker's private history only."""
    return {k: v for k, v in report.items() if k != "_fit_groups"}


class Watch:
    """Ask for the whole run again while a fit is under way."""

    def __init__(self, guard, run_id, evidence_digest):
        self.guard, self.run_id, self.evidence_digest = guard, run_id, evidence_digest
        self.next_check = time.monotonic() + RECHECK_SECONDS

    def __call__(self, force=False, before_loading=False):
        self.guard(force=force, before_loading=before_loading)
        if force or time.monotonic() >= self.next_check:
            if cohort.digest(list(cohort.read_run(self.run_id))) != self.evidence_digest:
                raise Changed("Evidence changed during the benchmark")
            self.next_check = time.monotonic() + RECHECK_SECONDS


def language_only(examples):
    """Only models fitted here on these examples take part."""
    for example in examples:
        example.vector = example.incumbent = example.replays = None
    return examples


def measurements(metrics):
    """Drop the empty column for recorded answers, which came from other models."""
    kept = dict(metrics, scores={k: v for k, v in metrics["scores"].items() if k != "recorded"},
                comparisons={k: v for k, v in metrics["comparisons"].items() if not k.endswith("_vs_recorded")})
    if "test_apart" in metrics:
        kept["test_apart"] = {source: measurements(own) for source, own in metrics["test_apart"].items()}
    return kept
