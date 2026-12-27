#!/usr/bin/env python3
"""Offline comparison on verified turns. Only aggregate reports leave memory."""
import argparse
import fcntl
import hashlib
import json
import os
import re
import subprocess
import sys
import time
from datetime import datetime, timezone
from functools import partial
from importlib.metadata import version

import admission
import artifacts
import cohort
import verified
from cohort import Unavailable

sys.path.insert(0, str(cohort.ROOT.parent))
from challengers import data, evaluate, runner

MODEL = "embeddinggemma"
TOKEN = re.compile(r"[^\W_]+|[.?!;\n]", re.UNICODE)
CURRENT = {"operator_request", "program_request", "assistant_turn_end"}
MAX_WORDS = 512


def terms(spans, order=3):
    """Bound each role separately. Never make a phrase by joining speakers."""
    for role, text in spans.items():
        if role not in CURRENT:
            continue
        window, count = [], 0
        for match in TOKEN.finditer(text):
            word = match.group()
            if not word.isalpha() or len(word) > 64:
                window.clear()
                continue
            count += 1
            window = [*window, word.casefold()][-order:]
            for n in range(1, len(window) + 1):
                yield role + "/" + " ".join(window[-n:])
            if count >= MAX_WORDS:
                break


def text_matrix(train, held, order=3):
    import numpy as np
    from sklearn.feature_extraction.text import TfidfVectorizer

    vocabulary = TfidfVectorizer(analyzer=partial(terms, order=order), sublinear_tf=True, min_df=2,
                                 max_features=65536, dtype=np.float64)
    train_x = vocabulary.fit_transform(e.spans for e in train)
    held_x = vocabulary.transform(e.spans for e in held)
    return train_x, held_x


def probe(train_x, y, held_x):
    import numpy as np
    from sklearn.linear_model import LogisticRegression

    started = time.monotonic()
    model = LogisticRegression(C=4.0, solver="liblinear", random_state=718, max_iter=200).fit(train_x, y)
    fitted = time.monotonic()
    p = model.predict_proba(held_x)[:, 1]
    done = time.monotonic()
    if not np.isfinite(p).all() or int(model.n_iter_.max()) >= model.max_iter:
        raise Unavailable("Probe did not produce a converged fit")
    return p, {"columns": train_x.shape[1], "fit_ms": round((fitted - started) * 1000, 2),
               "batch_predict_ms": round((done - fitted) * 1000, 2), "predictions": held_x.shape[0]}


def reference(run, numeric, examples):
    """Reproduce the original full test before aligning its predictions by ID."""
    if run["id"] != numeric.meta["run_id"] or run["manifest_digest"] != numeric.meta["manifest_digest"]:
        raise Unavailable("Different numeric and text manifests")
    for name, part in zip(cohort.PARTS, data.PARTS):
        if [r["id"] for r in numeric.parts[part]] != run[name + "_ids"]:
            raise Unavailable("The frozen partitions differ")
    lookup = {r["id"]: r for part in data.PARTS for r in numeric.parts[part]}
    for e in examples:
        row = lookup[e.id]
        if (row["target"], row["family"], row["source"]) != (e.target, e.group, e.source):
            raise Unavailable("A source, family or target changed")
    p = evaluate.baseline(numeric.meta, data.matrix(numeric.evaluation, numeric.meta["model"]),
                          data.labels(numeric.parts["test"]))
    return {row["id"]: score for row, score in zip(numeric.evaluation, p, strict=True)}


def sample_scores(held, predictions):
    rows = [{"target": e.target, "family": e.group} for e in held]
    parts = {name: [] for name in ("calibration", "test")}
    for i, e in enumerate(held):
        name = e.source if cohort.scored_apart(e) else e.part
        parts.setdefault(name, []).append(i)
    return {key: evaluate.section(rows, predictions, idx, key != "calibration")
            for key, idx in parts.items()}


def fit(examples, saved, vectors=None):
    import numpy as np
    from scipy.sparse import csr_matrix, hstack

    train = [e for e in examples if e.part == "train"]
    held = [e for e in examples if e.part != "train"]
    y = np.array([int(e.target == "true") for e in train])
    predictions = {"saved": np.array([saved[e.id] for e in held])}
    timing = {}

    def add(name, left, right):
        predictions[name], timing[name] = probe(left, y, right)

    start = time.monotonic()
    first, later = text_matrix(train, held, order=1)
    timing["unigram_tfidf_ms"] = round(1000 * (time.monotonic() - start), 2)
    add("unigrams", first, later)
    del first, later
    start = time.monotonic()
    tx, hx = text_matrix(train, held)
    timing["tfidf_ms"] = round(1000 * (time.monotonic() - start), 2)
    add("word_1_to_3", tx, hx)
    if vectors is not None:
        left = np.asarray([vectors[e.id] for e in train])
        right = np.asarray([vectors[e.id] for e in held])
        add("stored", left, right)
        add("stored_and_words", hstack([csr_matrix(left), tx], format="csr"),
            hstack([csr_matrix(right), hx], format="csr"))
    report = sample_scores(held, predictions)
    calibration = report["calibration"]["methods"]
    return {
        "timing": timing, "calibration": report.pop("calibration"), "test": report.pop("test"),
        "test_apart": report,
        "lowest_calibration_loss": min(calibration, key=lambda name: calibration[name]["log_loss"]),
    }


def matched(examples, rows, both, reconstruct):
    lookup = {row["id"]: row for row in rows}
    vectors, late = {}, 0
    for e in examples:
        if both:
            if e.vector is not None:
                vectors[e.id] = e.vector
            continue
        role = "operator_request" if "operator_request" in e.spans else "program_request"
        try:
            vectors[e.id], after = cohort.vector_for({role: e.spans[role]}, lookup[e.id], MODEL, reconstruct)
            late += int(after)
        except Unavailable:
            continue
    return [e for e in examples if e.id in vectors], vectors, late


def compare(run, rows, numeric, reconstruct):
    from threadpoolctl import threadpool_limits

    if not verified.applies(run):
        raise Unavailable("Requires a turn fact with a reviewed text projection")
    proof = cohort.validate
    if run.get("left_out"):
        verified.hold(run, rows)
        proof = verified.check
    examples, omissions = cohort.prepare(run, rows, MODEL, reconstruct, proof)
    if not examples or any(e.target not in ("true", "false") for e in examples):
        raise Unavailable("Requires verified binary turn facts")
    # Each current role contributes at most MAX_WORDS tokens, regardless of
    # how much boilerplate was attached. Bound the actual vocabulary work.
    if sum(min(MAX_WORDS, len(text)) for e in examples for role, text in e.spans.items()
           if role in CURRENT) > 2_000_000:
        raise Unavailable("Too many tokens for a bounded CPU fit")
    saved = reference(run, numeric, examples)
    studies = {}

    def study(name, subset, vectors=None, late=0):
        out = studies[name] = {"support": cohort.support(subset), "late_vectors": late,
                               "still_needed": list(cohort.requirements(subset, run["policy"]))}
        if not out["still_needed"]:
            out.update(fit(subset, saved, vectors))

    with threadpool_limits(limits=1):
        study("verified_text", examples)
        for name, both in (("prompt", False), ("prompt_and_closing", True)):
            subset, vectors, late = matched(examples, rows, both, reconstruct)
            study(name, subset, vectors, omissions["later_vectors_reconstructed"] if both else late)
    return {"state": "compared" if any("test" in r for r in studies.values()) else "insufficient",
            "omissions": omissions, "text_not_verified": verified.summary(run), "studies": studies,
            "numeric_train_cases": numeric.meta["train"]}


def software():
    inputs = ("fast_reader.py", "artifacts.py", "cohort.py", "questions.py", "verified.py",
              "manifest.sql", "fast_vectors.sql")
    return cohort.digest([{f: (cohort.ROOT / f).read_text() for f in inputs},
                          runner.software(), version("scipy")])


def role_digest(text):
    # SQL filters out unrelated text. cohort.vector_for rechecks the exact
    # boundaries, role, timestamp, model and vector before the fit.
    compact = text.translate(str.maketrans("", "", " \t\n\r\f\v"))
    return hashlib.sha256(compact.encode()).hexdigest()


def turn_vectors(run, rows):
    wanted = []
    lookup = {}
    for row in rows:
        try:
            spans = cohort.spans_for(run["variant"], row["spans"])
        except Unavailable:
            continue
        prompt = "program_request" if "program_request" in spans else "operator_request"
        wanted.append({"id": row["id"], "turn_id": row["source_turn"],
                       "prompt": role_digest(spans[prompt]),
                       "assistant": role_digest(spans["assistant_turn_end"])})
        lookup[row["id"]] = row
    sql = (cohort.ROOT / "fast_vectors.sql").read_text()
    # Bound each psql variable below the system limit for one argument.
    for start in range(0, len(wanted), 400):
        batch = wanted[start:start + 400]
        pending = {row["id"] for row in batch}
        for vector in cohort.query(sql, wanted=cohort.canonical(batch).decode()):
            if vector["id"] not in pending:
                raise Unavailable("Unexpected or duplicate turn vector")
            pending.remove(vector["id"])
            lookup[vector["id"]]["vectors"] = vector["vectors"]


def snapshot(run_id):
    numeric = data.read(run_id)
    run, rows = cohort.read_run(run_id)
    if run["id"] != run_id or not verified.applies(run):
        raise Unavailable("Missing turn manifest")
    if run.get("left_out"):
        verified.hold(run, rows)
        turn_vectors(run, rows)
    else:
        cohort.validate(run, rows)
    return run, rows, numeric, cohort.digest([run, rows, numeric.fingerprint])


def run_once(root, run_id, reconstruct):
    started = time.monotonic()
    build = software()
    run, rows, numeric, evidence = snapshot(run_id)
    key = cohort.digest([build, evidence, reconstruct])
    summary = {"run_id": run_id, "digest": key, "activates": False,
               "vector_scope": "reconstructed" if reconstruct else "as_of"}
    if (root / (key + ".json")).is_file():
        return {**summary, "state": "unchanged"}
    if run.get("left_out"):
        verified.hold(run, rows, freeze=True)
    result = compare(run, rows, numeric, reconstruct)
    if snapshot(run_id)[-1] != evidence or software() != build:
        raise Unavailable("Reader or evidence changed during comparison")
    result.update(summary, finished_at=datetime.now(timezone.utc).isoformat(),
                  software=build, evidence_digest=evidence, scope=runner.scope(run),
                  manifest_digest=run["manifest_digest"], model_digest=numeric.meta["model_digest"],
                  embedding_model=MODEL, elapsed_seconds=round(time.monotonic() - started, 3))
    runner.record(root, result)
    return result


def latest(root, reconstruct):
    previous = {}
    for past in runner.history(root):
        previous.setdefault(past["scope"], past["finished_at"])
    jobs = [j for j in data.fetch("pick.sql") if verified.applies(j)]
    states = {}
    for job in sorted(jobs, key=lambda j: (previous.get(runner.scope(j), ""), "program" in j["variant"])):
        try:
            report = run_once(root, job["run_id"], reconstruct)
        except (Unavailable, data.Unsupported):
            states[runner.scope(job)] = "unavailable"
            continue
        if report["state"] != "unchanged":
            return {**report, "earlier": states}
        states[runner.scope(job)] = "unchanged"
    return {"activates": False, "state": "unavailable" if "unavailable" in states.values()
            else "unchanged", "scopes": states}


def history(root, run_id):
    """Check the stored digests against the present facts before showing results."""
    current = {}
    build = software()
    for report in runner.history(root):
        run = report["run_id"]
        if run_id is not None and run_id != run:
            continue
        withheld = {"run_id": run, "activates": False, "state": "invalidated"}
        if report["software"] != build:
            yield {**withheld, "reason": "reader changed"}
            continue
        if run not in current:
            if len(current) >= 8:
                break
            try:
                current[run] = snapshot(run)[-1]
            except (Unavailable, data.Unsupported, OSError, subprocess.SubprocessError):
                current[run] = None
        if current[run] is None:
            yield {**withheld, "state": "unavailable", "reason": "evidence could not be verified"}
        elif current[run] != report["evidence_digest"]:
            yield {**withheld, "reason": "evidence changed"}
        else:
            yield report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id", type=int, nargs="?")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--history", action="store_true")
    mode.add_argument("--one", action="store_true")
    parser.add_argument("--reconstruct-vectors", action="store_true")
    args = parser.parse_args()
    if args.one and args.run_id is not None or (not args.one and not args.history and (args.run_id or 0) <= 0):
        parser.error("Choose a positive run ID, --one or --history [ID]")
    os.umask(0o077)
    try:
        root = artifacts.private_root() / "fast_reader"
        root.mkdir(mode=0o700, exist_ok=True)
        if root.is_symlink() or root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077:
            raise Unavailable("The results directory must be private")
        if args.history:
            result = list(history(root, args.run_id))[:50]
        else:
            admission.capacity(False)
            admission.check_services()
            with (root / "fit.lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                if args.one:
                    result = latest(root, args.reconstruct_vectors)
                else:
                    result = run_once(root, args.run_id, args.reconstruct_vectors)
    except (Unavailable, data.Unsupported) as exc:
        result = {"activates": False, "state": "unavailable", "reason": str(exc)}
    except (ImportError, OSError, ValueError, TypeError, KeyError, ArithmeticError,
            RuntimeError, subprocess.SubprocessError) as exc:
        result = {"activates": False, "state": "unavailable", "reason": type(exc).__name__}
    print(json.dumps(result, allow_nan=False))
    return 2 if isinstance(result, dict) and result.get("state") == "unavailable" else 0


if __name__ == "__main__":
    raise SystemExit(main())
