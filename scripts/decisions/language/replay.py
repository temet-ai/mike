#!/usr/bin/env python3
"""Compare the deployed answers, Mike vectors, frozen Qwen and a supervised adapter."""
import argparse
import fcntl
import json
import os
import subprocess
import sys
import time
from collections import Counter
from importlib.metadata import version
from pathlib import Path

import artifacts
import cohort
import handoff
import resume
import verified
from cohort import Unavailable
from compare import experiment
from questions import QUESTION
from reader import RANK, Budget, check_base, load_base, tokenize, watch_layers


class Insufficient(Unavailable):
    """Do not retry this cohort before its evidence changes."""


def choose(examples, policy, report):
    matched = [row for row in examples if row.vector is not None]
    report["available_text"] = cohort.support(examples)
    report["matched"] = cohort.support(matched)
    report["missing_for_three_way"] = list(cohort.requirements(matched, policy))
    if report["missing_for_three_way"]:
        report["comparison"] = "language_only"
        requirements = list(cohort.requirements(examples, policy))
        if requirements:
            raise Insufficient(". ".join(requirements))
        return examples
    report["comparison"] = "same_examples"
    return matched


def choose_verified(examples, run, previous, report):
    report["comparison"] = "language_only"
    report["available_text"] = support = cohort.support(examples)
    lacking = list(cohort.requirements(examples, run["policy"]))
    if lacking:
        raise Insufficient(". ".join(lacking))
    if previous is not None:
        from admission import fit_reason
        reason = fit_reason({
            "policy": run["policy"], "train": {"by_answer": support["train"]["classes"]},
            "calibration": {"cases": support["calibration"]["rows"], "groups": support["calibration"]["groups"]},
            "test": support["test"], "fresh": len(verified.training_groups(examples).difference(previous["_fit_groups"])),
        }, previous)
        if reason:
            raise Insufficient(reason)
    return examples


def replay(args, report, guard=None):
    start = time.monotonic()
    partial = getattr(args, "verified_only", False)
    previous = getattr(args, "previous", None)
    run, rows = cohort.read_run(args.run_id)
    report.update({key: run[key] for key in ("id", "point", "variant", "axis", "manifest_digest",
                                              "reserved", "windows", "decision")})
    report["embedding_model"] = args.embedding_model
    report["vector_scope"] = "reconstructed" if args.reconstruct_vectors else "as_of"
    report["code_digest"] = artifacts.code_digest()
    report["evidence_digest"] = cohort.digest([run, rows])
    if run["axis"] not in QUESTION:
        raise Unavailable("This axis needs a reviewed question")
    if run.get("refused"):
        report["refused"] = run["refused"]
    if run.get("left_out"):
        report["text_not_verified"] = verified.summary(run)
    if partial:
        # Freeze before anything reads the text. The measurements must not shape the selection.
        selection = verified.hold(run, rows, freeze=args.base is not None)
        report.update(projection=verified.PROJECTION, projection_digest=selection["selection_digest"],
                      offline_only=True)
    examples, omissions = cohort.prepare(run, rows, args.embedding_model, args.reconstruct_vectors,
                                         verified.check if partial else cohort.validate)
    report["omissions"] = omissions
    if partial:
        del omissions["unusable_vectors"], omissions["later_vectors_reconstructed"]
        choose_verified(verified.language_only(examples), run, previous, report)
    else:
        choose(examples, run["policy"], report)
    if args.base is None:
        report["status"] = "eligible_before_tokenization"
        return

    if guard is None:
        from admission import Guard
        guard = Guard(run, require_current=False)
    if partial:
        guard = verified.Watch(guard, args.run_id, report["evidence_digest"])
    budget = Budget(args.seconds, args.pause_file, guard)
    report["base_digest"] = check_base(args.base, budget)
    from transformers import AutoTokenizer

    tokenizer = AutoTokenizer.from_pretrained(args.base, local_files_only=True, trust_remote_code=False)
    within = tokenize(examples, tokenizer, QUESTION[run["axis"]], args.max_tokens, budget)
    report["over_token_limit"] = len(examples) - len(within)
    if partial:
        kept = {e.id for e in within}
        report["over_token_limit_by_part"] = Counter(e.part for e in examples if e.id not in kept)
        chosen = choose_verified(within, run, previous, report)
    else:
        chosen = choose(within, run["policy"], report)
    seed = int((report["projection_digest"] if partial else run["manifest_digest"])[:16], 16)
    report.update(seed=seed, rank=RANK, max_tokens=args.max_tokens,
                  torch=version("torch"), transformers=version("transformers"),
                  tokenized_digest=cohort.digest([(e.id, e.tokens) for e in chosen]))
    budget()
    guard(force=True, before_loading=True)
    pending = resume.Pending(report, budget) if getattr(args, "run_on", None) else None
    try:
        fit(args, report, guard, budget, run, rows, chosen, pending, start)
    except (verified.Changed, cohort.Refused):
        if pending:
            pending.clear()
        raise
    if pending:
        pending.clear()


def fit(args, report, guard, budget, run, rows, chosen, pending, start):
    model = load_base(args.base)
    if pending:
        watch_layers(model, budget)
    readers, predictions = {}, {}
    metrics = experiment(chosen, model, report["seed"], run["policy"]["min_class_examples"], budget,
                         run["policy"], readers, predictions, pending)
    budget()
    # A superseding label or a changed input during a slow fit voids the comparison.
    if cohort.digest(list(cohort.read_run(args.run_id))) != report["evidence_digest"]:
        raise verified.Changed("Evidence changed during fitting. Repeat with the newest trainer manifest.")
    if guard is not None:
        guard(force=True)
    if artifacts.code_digest() != report["code_digest"]:
        raise verified.Changed("Reader code changed during fitting. Retry with the new reader.")
    if "projection_digest" in report:
        verified.confirm(run, rows, report["projection_digest"])
        report.update(verified.measurements(metrics), status="compared",
                      _fit_groups=sorted(verified.training_groups(chosen)),
                      elapsed_seconds=round(time.monotonic() - start, 2))
        return
    report.update(metrics)
    candidate = handoff.create(run, report, chosen, predictions, cohort.validate(run, rows))
    report["decides_from"] = candidate["decides_from"]
    report["artifact_digest"] = artifacts.store(run, report, readers, candidate)
    report["elapsed_seconds"] = round(time.monotonic() - start, 2)
    report["status"] = "compared"


def run_cli(args):
    report = {"status": "unavailable", "run_id": args.run_id}
    try:
        os.nice(10)
        # The lock is machine-local, contains no training data and vanishes on exit.
        if args.base is None:
            replay(args, report)
        else:
            with (artifacts.private_root() / "worker.lock").open("a") as lock, Path(__file__).open("rb") as current:
                for file in (lock, current):
                    fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
                replay(args, report)
    except BlockingIOError:
        report["reason"] = "This worker is already replaying a manifest"
    except Unavailable as exc:
        report["reason"] = str(exc)
    except (OSError, subprocess.SubprocessError, ImportError, RuntimeError) as exc:
        report["reason"] = "Local replay failed (" + type(exc).__name__ + ")"
    print(json.dumps(verified.public(report), indent=2, sort_keys=True, allow_nan=False))
    return 2 if report["status"] == "unavailable" else 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id", type=int, help="ID from decisions.learning_runs")
    parser.add_argument("--base", type=Path, help="Pinned clean Qwen directory. Omit for eligibility only.")
    parser.add_argument("--embedding-model", default="embeddinggemma")
    parser.add_argument("--reconstruct-vectors", action="store_true",
                        help="Allow later calculations on identical frozen text, reported separately")
    parser.add_argument("--verified-only", action="store_true",
                        help="Benchmark the language readers on the turn receipts whose text can be verified")
    parser.add_argument("--pause-file", type=Path, help="Stop between examples when this file exists")
    parser.add_argument("--max-tokens", type=int, default=3500)
    parser.add_argument("--seconds", type=int, default=3600)
    options = parser.parse_args()
    if options.run_id <= 0 or options.seconds <= 0 or not 1 <= options.max_tokens <= 3500:
        parser.error("Use a positive run ID and duration, and a token limit from 1 to 3500")
    sys.exit(run_cli(options))
